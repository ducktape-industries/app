//! Where the reader of the intro is, and what every part of a page looks like at a moment. A turn from one page to the next is one
//! clock in seconds, so a finger can hold it, run it on or run it back. Time moves the picture and never the page.

use ducktape_intro::{Figure, GOES_BACK, HELD_GOES, HELD_UNTIL, HURRIES, STACKS, TURNS};

pub const PAGES: usize = Figure::ALL.len();
pub const LAST: usize = PAGES - 1;

/// When the words of the page that goes give way to those of the page that comes.
const PAGE_COMES: f32 = 0.36;
const TAPE_LAID: [f32; 2] = [TURNS, TURNS + 0.72];
/// On the last page the tape is torn, the words come after it, and then the page rests.
const TAPE_CUT: f32 = 2.05;
const LAST_SAYS: f32 = 2.10;
const LAST_RESTS: f32 = 2.60;
/// How far a finger goes to take a turn as far as it can.
const HELD_ACROSS: f32 = 170.;
const WALL_STANDS: f32 = 0.40;
const WALL_IS_DOWN: f32 = 1.45;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    to: usize,
    at: f32,
    goes: Goes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    On,
    Back,
    /// After a finger that has it this far on its way to a page; to one on the other side it goes by where it began.
    Held {
        to: Option<usize>,
        until: f32,
    },
}

impl Turn {
    fn is_held(&self) -> bool {
        matches!(self.goes, Goes::Held { .. })
    }

    /// Whether a finger or a key can still take it either way.
    fn is_loose(&self) -> bool {
        self.goes != Goes::On
    }

    /// Whether it is where a finger has it.
    fn rests(&self) -> bool {
        match self.goes {
            Goes::On | Goes::Back => false,
            Goes::Held { to: None, .. } => self.at == 0.,
            Goes::Held {
                to: Some(to),
                until,
            } => (to == self.to) & (self.at == until),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Now {
    Opens(f32),
    Rests,
    Turns(Turn),
    /// The reader is past it: a wall grows over the page and comes down.
    Leaves(f32),
}

/// What the figure shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shows {
    Stacks(f32),
    Stands(usize),
    Turns { from: usize, to: usize, at: f32 },
}

#[derive(Clone, Debug)]
pub struct Story {
    page: usize,
    now: Now,
    wants: Option<usize>,
}

pub fn part(x: f32, from: f32, to: f32) -> f32 {
    ((x - from) / (to - from)).clamp(0., 1.)
}

pub fn slowing(x: f32) -> f32 {
    1. - (1. - x).powi(3)
}

impl Story {
    pub fn new() -> Self {
        Self {
            page: 0,
            now: Now::Opens(0.),
            wants: None,
        }
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn rests(&self) -> bool {
        self.now == Now::Rests
    }

    pub fn turns(&self) -> bool {
        matches!(self.now, Now::Turns(_))
    }

    /// Whether the next picture of the page differs from this one.
    pub fn moves(&self) -> bool {
        match self.now {
            Now::Turns(turn) => !turn.rests(),
            Now::Rests => false,
            Now::Opens(_) | Now::Leaves(_) => true,
        }
    }

    /// Whether the page is all there is to see: nothing of what comes after it shows yet.
    pub fn covers(&self) -> bool {
        !matches!(self.now, Now::Leaves(at) if at >= WALL_STANDS)
    }

    pub fn left(&self) -> bool {
        matches!(self.now, Now::Leaves(_))
    }

    /// Nothing is on its way any more: where less motion is asked for, or a hand takes the figure.
    pub fn settle(&mut self) {
        match self.now {
            Now::Opens(_) => self.now = Now::Rests,
            Now::Turns(turn) => self.arrive(turn),
            Now::Rests | Now::Leaves(_) => {}
        }
    }

    pub fn leave(&mut self) {
        if !self.left() {
            self.now = Now::Leaves(0.);
        }
    }

    pub fn go(&mut self, to: usize) {
        let to = to.min(LAST);
        match &mut self.now {
            Now::Leaves(_) => {}
            Now::Turns(turn) if turn.is_loose() & (to == turn.to) => {
                turn.goes = Goes::On;
                self.wants = None;
            }
            Now::Turns(turn) => {
                if turn.is_loose() {
                    turn.goes = Goes::Back;
                }
                self.wants = Some(to);
            }
            Now::Opens(_) | Now::Rests if to == self.page => {}
            Now::Opens(_) | Now::Rests => {
                self.now = Now::Turns(Turn {
                    to,
                    at: 0.,
                    goes: Goes::On,
                });
            }
        }
    }

    fn beside(page: usize, ahead: bool) -> Option<usize> {
        match ahead {
            true => (page < LAST).then_some(page + 1),
            false => page.checked_sub(1),
        }
    }

    /// One page on or back from where it is on its way to.
    pub fn step(&mut self, ahead: bool) {
        let heads_for = match self.now {
            Now::Turns(turn) if turn.goes == Goes::On => turn.to,
            _ => self.page,
        };
        if let Some(to) = Self::beside(self.wants.unwrap_or(heads_for), ahead) {
            self.go(to);
        }
    }

    /// A finger has gone `far` points the way of a turn: the old page falls as far as it went.
    pub fn hold(&mut self, ahead: bool, far: f32) {
        let to = Self::beside(self.page, ahead);
        let until = part(far, 0., HELD_ACROSS) * HELD_UNTIL;
        let goes = Goes::Held { to, until };
        match (self.now, to) {
            (Now::Turns(turn), _) if turn.is_loose() => {
                self.now = Now::Turns(Turn { goes, ..turn });
                self.wants = None;
            }
            (Now::Opens(_) | Now::Rests, Some(to)) => {
                self.now = Now::Turns(Turn { to, at: 0., goes });
            }
            _ => {}
        }
    }

    /// The finger left: the turn goes on by itself, or back.
    pub fn let_go(&mut self, ahead: bool, goes_on: bool) {
        match &mut self.now {
            Now::Turns(turn) if turn.is_held() => match (Self::beside(self.page, ahead), goes_on) {
                (Some(to), true) => self.go(to),
                _ => turn.goes = Goes::Back,
            },
            _ if goes_on => self.step(ahead),
            _ => {}
        }
    }

    fn arrive(&mut self, turn: Turn) {
        if turn.goes == Goes::On {
            self.page = turn.to;
        }
        self.now = Now::Rests;
        if let Some(to) = self.wants.take() {
            self.go(to);
        }
    }

    /// `seconds` later. Answers whether the wall has come down, and with it all of this.
    pub fn tick(&mut self, seconds: f32) -> bool {
        match &mut self.now {
            Now::Rests => {}
            Now::Opens(at) => {
                *at += seconds;
                if *at > STACKS {
                    self.now = Now::Rests;
                }
            }
            Now::Leaves(at) => {
                *at += seconds;
                return *at >= WALL_IS_DOWN;
            }
            Now::Turns(turn) => {
                match (turn.goes, self.wants) {
                    (Goes::On, None) => turn.at += seconds,
                    (Goes::On, Some(_)) => turn.at += seconds * HURRIES,
                    (Goes::Back, _) => turn.at -= seconds * GOES_BACK,
                    (Goes::Held { to, until }, _) => {
                        let until = if to == Some(turn.to) { until } else { 0. };
                        let far = until - turn.at;
                        turn.at += far.clamp(-seconds * GOES_BACK, seconds * HELD_GOES);
                        if turn.at == 0. {
                            turn.to = to.unwrap_or(turn.to);
                        }
                    }
                }
                let ends = if turn.to == LAST { LAST_RESTS } else { TURNS };
                let arrived = match turn.goes {
                    Goes::On => turn.at >= ends,
                    Goes::Back => turn.at <= 0.,
                    Goes::Held { .. } => false,
                };
                if arrived {
                    let turn = *turn;
                    self.arrive(turn);
                }
            }
        }
        false
    }

    pub fn shows(&self) -> Shows {
        match self.now {
            Now::Opens(at) => Shows::Stacks(at),
            Now::Turns(Turn { to, at, .. }) if at < TURNS => Shows::Turns {
                from: self.page,
                to,
                at,
            },
            Now::Turns(turn) => Shows::Stands(turn.to),
            Now::Rests | Now::Leaves(_) => Shows::Stands(self.page),
        }
    }

    /// Whose words are up, none while there are none. They stand still beside what moves: all of a page's are there at once, and all give
    /// way at once to the next page's.
    pub fn says(&self) -> Option<usize> {
        match self.now {
            Now::Turns(Turn { at, .. }) if at < PAGE_COMES => Some(self.page),
            Now::Turns(Turn { to: LAST, at, .. }) => (at >= LAST_SAYS).then_some(LAST),
            Now::Turns(turn) => Some(turn.to),
            Now::Opens(_) | Now::Rests | Now::Leaves(_) => Some(self.page),
        }
    }

    /// Whether there is anything left to skip.
    pub fn skips(&self) -> bool {
        match self.now {
            Now::Turns(Turn { to: LAST, at, .. }) => at < PAGE_COMES,
            _ => self.page != LAST,
        }
    }

    /// How far the last page's tape is paid out, from 0 to 1, and for how long it has been torn off.
    pub fn tape(&self) -> Option<(f32, f32)> {
        match self.now {
            Now::Turns(Turn { to: LAST, at, .. }) => {
                let t = part(at, TAPE_LAID[0], TAPE_LAID[1]);
                Some((t * t * (3. - 2. * t), (at - TAPE_CUT).max(0.)))
            }
            _ => None,
        }
    }

    /// How far the wall has grown, then how long it has been coming down.
    pub fn wall(&self) -> Option<(f32, Option<f32>)> {
        match self.now {
            Now::Leaves(at) => Some((
                part(at, 0.06, 0.38),
                (at >= WALL_STANDS).then_some(at - WALL_STANDS),
            )),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> Story {
        let mut story = Story::new();
        story.settle();
        story
    }

    fn after(story: &mut Story, seconds: f32) {
        for _ in 0..(seconds * 100.).round() as usize {
            story.tick(0.01);
        }
    }

    #[test]
    fn time_never_turns_a_page() {
        let mut story = Story::new();
        after(&mut story, 60.);
        assert_eq!((story.page(), story.rests()), (0, true));
    }

    #[test]
    fn there_are_words_to_read_from_the_first_moment() {
        let mut story = Story::new();
        assert_eq!(story.says(), Some(0));
        story.go(1);
        for _ in 0..200 {
            story.tick(0.01);
            assert!(story.says().is_some());
        }
        assert_eq!(story.says(), Some(1));
    }

    #[test]
    fn a_turn_asked_for_on_the_way_comes_after_the_one_that_goes() {
        let mut story = opened();
        story.step(true);
        after(&mut story, 0.2);
        story.step(true);
        story.step(true);
        after(&mut story, 6.);
        assert_eq!((story.page(), story.rests()), (3, true));
    }

    #[test]
    fn neither_end_has_a_page_beyond_it() {
        let mut story = opened();
        story.step(false);
        assert_eq!((story.page(), story.rests()), (0, true));
        story.go(LAST);
        after(&mut story, 3.);
        story.step(true);
        assert_eq!((story.page(), story.rests()), (LAST, true));
    }

    #[test]
    fn a_finger_that_comes_back_leaves_the_page_as_it_was() {
        let mut story = opened();
        story.go(1);
        after(&mut story, 2.);
        story.hold(true, 90.);
        after(&mut story, 5.);
        assert!(matches!(story.shows(), Shows::Turns { from: 1, to: 2, .. }));
        assert!(!story.moves());
        story.hold(false, 40.);
        after(&mut story, 5.);
        assert!(matches!(story.shows(), Shows::Turns { from: 1, to: 0, .. }));
        story.let_go(false, false);
        after(&mut story, 1.);
        assert_eq!((story.page(), story.rests()), (1, true));
    }

    #[test]
    fn a_page_that_is_rubbed_falls_no_faster_than_it_may() {
        let mut story = opened();
        story.go(1);
        after(&mut story, 2.);
        let mut last = 0_f32;
        for i in 0..200 {
            story.hold(i / 10 % 5 == 0, 200.);
            story.tick(0.01);
            let Shows::Turns { to, at, .. } = story.shows() else {
                panic!("nothing turns");
            };
            let at = if to == 2 { at } else { -at };
            let most = match at.abs() > last.abs() {
                true => HELD_GOES,
                false => GOES_BACK,
            };
            assert!((at - last).abs() < 0.01 * most + 1e-4, "{last} {at}");
            last = at;
        }
    }

    #[test]
    fn a_key_goes_on_from_the_page_a_finger_only_tried_to_turn() {
        let mut story = opened();
        story.hold(true, 90.);
        after(&mut story, 0.1);
        story.let_go(true, false);
        story.step(true);
        after(&mut story, 3.);
        assert_eq!((story.page(), story.rests()), (1, true));
    }

    #[test]
    fn a_page_on_its_way_back_can_be_taken_again() {
        let mut story = opened();
        story.hold(true, 170.);
        after(&mut story, 1.);
        story.let_go(true, false);
        after(&mut story, 0.5);
        let half_way = |story: &Story| match story.shows() {
            Shows::Turns { to: 1, at, .. } => at,
            other => panic!("{other:?}"),
        };
        let at = half_way(&story);
        assert!((0.2..0.3).contains(&at), "{at}");
        story.hold(true, 170.);
        after(&mut story, 0.05);
        assert!(half_way(&story) > at);
        story.let_go(true, false);
        story.step(true);
        after(&mut story, 1.1);
        assert_eq!((story.page(), story.rests()), (1, true));
    }

    #[test]
    fn a_finger_that_goes_far_turns_the_page() {
        let mut story = opened();
        story.hold(true, 200.);
        story.let_go(true, true);
        after(&mut story, 2.);
        assert_eq!((story.page(), story.rests()), (1, true));
    }

    #[test]
    fn the_last_page_says_nothing_until_its_tape_is_torn() {
        let mut story = opened();
        story.go(LAST);
        after(&mut story, 1.5);
        assert_eq!(story.says(), None);
        assert!(
            story
                .tape()
                .is_some_and(|(paid, torn)| paid > 0. && torn == 0.)
        );
        after(&mut story, 0.65);
        assert_eq!(story.says(), Some(LAST));
        assert!(!story.skips());
    }

    #[test]
    fn what_comes_after_it_shows_only_once_the_wall_stands() {
        let mut story = opened();
        story.leave();
        after(&mut story, 0.3);
        assert!(story.covers());
        after(&mut story, 0.2);
        assert!(!story.covers());
        assert!((0..200).any(|_| story.tick(0.01)));
    }

    #[test]
    fn nothing_is_turned_once_it_is_left() {
        let mut story = opened();
        story.leave();
        story.step(true);
        story.hold(true, 100.);
        story.let_go(true, true);
        assert!(story.left());
        assert_eq!(story.page(), 0);
    }
}
