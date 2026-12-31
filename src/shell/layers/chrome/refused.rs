//! What the chrome says of a node only a press brings back: beside the bar's dot in words, and in the sidebar by the
//! network's mark, which steps out of its tile over the rows with why and that press, and goes home at it. The
//! rows are drawn moving; the program among them hears one new height, as they rest under the card or leave it.

use super::network_rail::{TILE, tile_at, worn};
use super::{BAR, Chrome, NETWORK_RAIL};
use crate::shell::entities::{Bar, Refused, Session};
use crate::shell::ink::{BODY, Ink, Kind, Press, SECONDARY, button, sans, tall};
use crate::shell::layouts::DrawnLayout;
use design::type_scale::Step;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::{self, Part};
use ducktape_host::session::{KnownNetwork, Link};
use gpui_kit::*;
use rt::time::Instant;
use std::time::Duration;

const CARD: f32 = 152.;
const EDGE: f32 = 14.;
const RISE: f32 = 8.;

const SHAKE: Duration = Duration::from_millis(300);
const SHAKES: f32 = 2.;
const SHAKEN: f32 = 3.4;

const FOLDS: [f32; 4] = [0.3, 0., 0.8, 0.15];
const SAYS: [f32; 4] = [0.2, 0., 0., 1.];

const OUT: Parts = Parts {
    step: Part::of(0, 460, [0.34, 1.4, 0.64, 1.]),
    room: Part::of(0, 420, [0.2, 0., 0., 1.]),
    words: [
        Part::of(160, 220, SAYS),
        Part::of(230, 220, SAYS),
        Part::of(300, 220, SAYS),
    ],
};
const HOME: Parts = Parts {
    step: Part::of(170, 420, [0.5, 0., 0.1, 1.]),
    room: Part::of(170, 360, [0.4, 0., 0.1, 1.]),
    words: [
        Part::of(0, 120, FOLDS),
        Part::of(25, 120, FOLDS),
        Part::of(50, 120, FOLDS),
    ],
};

struct Parts {
    step: Part,
    room: Part,
    words: [Part; 3],
}

impl Parts {
    fn over(&self) -> Duration {
        let ends = self.words.iter().chain([&self.step, &self.room]);
        ends.map(Part::over).max().unwrap_or_default()
    }
}

/// How far each part is: 0 with the mark in its tile, 1 with it in the card.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    step: f32,
    room: f32,
    words: [f32; 3],
}

impl Pose {
    const AT_HOME: Self = Self {
        step: 0.,
        room: 0.,
        words: [0.; 3],
    };
    const IN_THE_CARD: Self = Self {
        step: 1.,
        room: 1.,
        words: [1.; 3],
    };

    fn toward(self, to: Self, parts: &Parts, since: Duration) -> Self {
        let on_the_way = |from: f32, to: f32, part: &Part| from + (to - from) * part.at(since);
        Self {
            step: on_the_way(self.step, to.step, &parts.step),
            room: on_the_way(self.room, to.room, &parts.room),
            words: std::array::from_fn(|word| {
                on_the_way(self.words[word], to.words[word], &parts.words[word])
            }),
        }
    }
}

/// The mark out of its tile: on its way to the card, in it, or on its way home.
pub(super) struct SteppedOut {
    refused: Refused,
    out: bool,
    from: Pose,
    began: Instant,
    shakes: Duration,
}

/// What the sidebar draws of it in one frame.
pub(super) struct Room {
    /// How far down the rows are drawn.
    pub(super) down: f32,
    /// How much of their height the card has taken.
    pub(super) taken: f32,
    pub(super) card: AnyElement,
}

impl SteppedOut {
    pub(super) fn standing(refused: Refused, now: Instant) -> Self {
        Self {
            refused,
            out: true,
            from: Pose::IN_THE_CARD,
            began: now,
            shakes: Duration::ZERO,
        }
    }

    /// Where the mark is headed for now that its network is `refused` or no more.
    pub(super) fn follow(
        this: &mut Option<Self>,
        refused: Option<Refused>,
        moves: bool,
        now: Instant,
    ) {
        match (refused, this.as_mut()) {
            (Some(refused), _) if !moves => *this = Some(Self::standing(refused, now)),
            (None, _) if !moves => *this = None,
            (Some(refused), None) => {
                *this = Some(Self {
                    from: Pose::AT_HOME,
                    shakes: SHAKE,
                    ..Self::standing(refused, now)
                })
            }
            (Some(refused), Some(stepped)) => {
                stepped.refused = refused;
                stepped.head(true, now);
            }
            (None, Some(stepped)) => stepped.head(false, now),
            (None, None) => {}
        }
    }

    fn head(&mut self, out: bool, now: Instant) {
        if self.out == out {
            return;
        }
        *self = Self {
            refused: self.refused.clone(),
            out,
            from: self.pose(now),
            began: now,
            shakes: Duration::ZERO,
        };
    }

    fn way(&self) -> (Pose, &'static Parts) {
        match self.out {
            true => (Pose::IN_THE_CARD, &OUT),
            false => (Pose::AT_HOME, &HOME),
        }
    }

    fn since(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.began)
    }

    fn pose(&self, now: Instant) -> Pose {
        let (to, parts) = self.way();
        (self.from).toward(to, parts, self.since(now).saturating_sub(self.shakes))
    }

    fn rests(&self, now: Instant) -> bool {
        let (to, parts) = self.way();
        self.from == to || self.since(now) >= self.shakes + parts.over()
    }

    /// Its tile is `network`'s, so that one stands empty.
    pub(super) fn left(&self, network: &KnownNetwork) -> bool {
        let tile = self.refused.tile.as_ref();
        tile.is_some_and(|(_, own)| own.place().is(&network.place()))
    }

    pub(super) fn is_home(&self, now: Instant) -> bool {
        !self.out && self.rests(now)
    }

    fn shaken(&self, now: Instant) -> f32 {
        let since = self.since(now);
        if since >= self.shakes {
            return 0.;
        }
        let into = since.as_secs_f32() / self.shakes.as_secs_f32();
        SHAKEN * (into * SHAKES * std::f32::consts::TAU).sin() * (1. - into)
    }

    fn mark(&self, pose: Pose, now: Instant, ink: &Ink) -> Option<Div> {
        let (at, network) = self.refused.tile.as_ref()?;
        let between = |home: f32, card: f32| home + (card - home) * pose.step;
        let (home, card) = (tile_at(*at), [NETWORK_RAIL + EDGE, EDGE]);
        let mark = worn(network, ink)
            .debug_selector(|| "refused/mark".to_owned())
            .absolute()
            .left(px(between(home[0], card[0]) + self.shaken(now)))
            .top(px(BAR + between(home[1], card[1])));
        Some(mark)
    }
}

fn in_one(away: Words, refuses: &Words, stays: &Words) -> Words {
    let refuses = Words::joined([refuses.clone(), stays.clone()], " ");
    Words::joined([away, refuses], ". ")
}

impl Chrome {
    /// The room the refusal takes at the top of the rows, drawn again each frame until it rests.
    pub(super) fn refused_room(
        &mut self,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Room> {
        let (stepped, now) = (self.stepped_out.as_ref()?, motion::now(cx));
        let (pose, rests) = (stepped.pose(now), stepped.rests(now));
        match rests {
            false => window.request_animation_frame(),
            true if stepped.out => {}
            true => {
                let this = cx.weak_entity();
                window.on_next_frame(move |_, cx| {
                    let _ = this.update(cx, |this, cx| this.mark_is_home(cx));
                });
            }
        }
        let height = tall(CARD);
        let in_the_card = rests && stepped.out;
        let mark =
            (stepped.mark(pose, now, ink)).map(|mark| mark.child(self.landing.in_its_place()));
        let words = (pose.words != Pose::AT_HOME.words)
            .then(|| self.refused_words(&stepped.refused, pose.words, ink, Tongue::of(cx)));
        Some(Room {
            down: height * pose.room,
            taken: if in_the_card { height } else { 0. },
            card: div()
                .absolute()
                .inset_0()
                .children(words)
                .children(mark)
                .into_any_element(),
        })
    }

    fn refused_words(
        &self,
        refused: &Refused,
        [why, kept, again]: [f32; 3],
        ink: &Ink,
        t: Tongue,
    ) -> Stateful<Div> {
        let (away, refuses) = refused.link.away(&refused.network, t);
        let stays = Link::stays_here(t);
        let said = in_one(away, &refuses, &stays);
        let line = |step: Step, lit: Hsla, shown: f32, said: Words| {
            sans(400, step)
                .relative()
                .top(px(RISE * (1. - shown)))
                .opacity(shown)
                .text_color(lit)
                .child(said)
        };
        crate::a11y::live(
            div().id("refused"),
            Role::Status,
            accesskit::Live::Polite,
            said,
        )
        .absolute()
        .left(px(NETWORK_RAIL))
        .right_0()
        .top(px(BAR))
        .px(px(EDGE))
        .pt(px(EDGE))
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(TILE))
                .mb(px(RISE))
                .flex()
                .items_center()
                .justify_end()
                .opacity(again)
                .children(self.try_again(&refused.link, ink, t)),
        )
        .child(line(BODY, ink.ink, why, refuses))
        .child(line(SECONDARY, ink.muted, kept, stays))
    }

    pub(super) fn refused_in_words(&self, bar: &Bar, ink: &Ink, t: Tongue) -> Div {
        let (away, refuses) = bar.link.away(&bar.network, t);
        let stays = Link::stays_here(t);
        let said = crate::a11y::live(
            sans(400, BODY).id("refused"),
            Role::Status,
            accesskit::Live::Polite,
            in_one(away, &refuses, &stays),
        );
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(8.))
            .pr(px(8.))
            .whitespace_nowrap()
            .child(said.text_color(ink.muted).child(refuses))
            .children(self.try_again(&bar.link, ink, t))
    }

    fn try_again(&self, link: &Link, ink: &Ink, t: Tongue) -> Option<AnyElement> {
        let label = link.press(t)?;
        let press = self.on_session(Session::poll_now);
        Some(button(
            "reconnect",
            label,
            Kind::Small,
            press,
            Press::Ready,
            ink,
        ))
    }

    /// Out of its tile as the node refuses, home once it is asked again, and a hop as it is back.
    pub(super) fn mark_follows(&mut self, cx: &mut Context<Self>) {
        let frame = self.frame.read(cx).get();
        let (refused, away) = (frame.refused.clone(), frame.away.is_some());
        let has_rows = frame.layout != DrawnLayout::Bar;
        let moves = self.prefs.read(cx).get().motion && !cx.reduce_motion();
        let is_back = std::mem::replace(&mut self.was_away, away) && !away;
        let hops = is_back && moves && self.session.read(cx).get().link == Link::Connected;
        if hops {
            self.reached_again = Some(motion::now(cx));
            self.networks.update(cx, |_, cx| cx.notify());
        }
        let was_out = self.stepped_out.is_some();
        SteppedOut::follow(
            &mut self.stepped_out,
            refused,
            moves && has_rows,
            motion::now(cx),
        );
        if was_out != self.stepped_out.is_some() {
            self.networks.update(cx, |_, cx| cx.notify());
        }
    }

    fn mark_is_home(&mut self, cx: &mut Context<Self>) {
        let now = motion::now(cx);
        if self
            .stepped_out
            .take_if(|stepped| stepped.is_home(now))
            .is_some()
        {
            self.networks.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Duration, HOME, Instant, KnownNetwork, Link, OUT, Pose, Refused, SHAKE, SteppedOut,
    };
    use ducktape_host::locale::Phrase;

    fn refused() -> Option<Refused> {
        Some(Refused {
            tile: None,
            network: "duckpond".into(),
            link: Link::Disconnected(Phrase::as_is("node answered 403: forbidden")),
        })
    }

    fn after(from: Instant, ms: u64) -> Instant {
        from + Duration::from_millis(ms)
    }

    #[test]
    fn the_mark_shakes_in_its_tile_then_steps_out_and_rests() {
        let (mut mark, start) = (None, Instant::now());
        SteppedOut::follow(&mut mark, refused(), true, start);
        let stepped = mark.unwrap();
        let shaking = after(start, 40);
        assert_ne!(stepped.shaken(shaking), 0.);
        assert_eq!(stepped.pose(shaking), Pose::AT_HOME);
        let out = start + SHAKE + OUT.over();
        assert!(!stepped.rests(after(start, 400)) && stepped.rests(out));
        assert_eq!(stepped.shaken(out), 0.);
        assert_eq!(stepped.pose(out), Pose::IN_THE_CARD);
        assert!(!stepped.is_home(out));
    }

    #[test]
    fn a_mark_turned_back_on_its_way_goes_on_from_where_it_is() {
        let (mut mark, start) = (None, Instant::now());
        SteppedOut::follow(&mut mark, refused(), true, start);
        let turned = after(start, 420);
        let then = mark.as_ref().unwrap().pose(turned);
        assert!(then.step > 0., "it has not left its tile");
        SteppedOut::follow(&mut mark, None, true, turned);
        assert_eq!(mark.as_ref().unwrap().pose(turned), then);
        let home = turned + HOME.over();
        assert!(mark.as_ref().unwrap().is_home(home));
        let again = after(turned, 200);
        let then = mark.as_ref().unwrap().pose(again);
        SteppedOut::follow(&mut mark, refused(), true, again);
        let stepped = mark.unwrap();
        assert_eq!((stepped.pose(again), stepped.shaken(again)), (then, 0.));
        assert!(!stepped.is_home(home), "a refusal went home by itself");
    }

    #[test]
    fn a_mark_on_its_way_home_leaves_the_tile_of_the_network_switched_to_alone() {
        let known = |name: &str| KnownNetwork {
            name: name.into(),
            founded: 1,
            genesis: None,
            mark: ducktape_host::render::Worn::Nothing,
            shares_its_name: false,
            nodes: Vec::new(),
            in_hand: None,
            verifying: None,
            ended: None,
        };
        let (mut mark, now) = (None, Instant::now());
        let of_the_pond = refused().map(|refused| Refused {
            tile: Some((0, known("duckpond"))),
            ..refused
        });
        SteppedOut::follow(&mut mark, of_the_pond, true, now);
        SteppedOut::follow(&mut mark, None, true, after(now, 900));
        let stepped = mark.unwrap();
        assert!(stepped.left(&known("duckpond")));
        assert!(!stepped.left(&known("dachshund")));
    }

    #[test]
    fn with_motion_off_the_mark_stands_in_the_card_and_is_home_at_once() {
        let (mut mark, now) = (None, Instant::now());
        SteppedOut::follow(&mut mark, refused(), false, now);
        assert!(mark.as_ref().unwrap().rests(now));
        assert_eq!(mark.as_ref().unwrap().pose(now), Pose::IN_THE_CARD);
        SteppedOut::follow(&mut mark, None, false, now);
        assert!(mark.is_none());
    }
}
