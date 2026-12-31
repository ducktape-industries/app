//! The mark over a window as the app opens, the logo of the network it opens on or the app's own mark, whose strip of tape
//! is drawn out: in the middle until what this device kept of the first screen is read, then on its way to where the mark
//! stands in that screen, uncovered from the top down, and again from the middle there to its place; one mark all the way.
use super::Worn;
use super::app_mark::ABOVE_THE_MIDDLE;
use crate::motion::{self, Curve, Part};
use crate::session::{Reads, Screen, Shared};
use gpui_kit::{
    AnyElement, App, Bounds, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Styled as _, Window, canvas, div, fill, linear_color_stop, linear_gradient, point, px,
    size,
};
use rt::time::Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const STANDS: f32 = 88.;

const DRAWN_OUT: Part = Part::of(0, 500, [0., 0., 1., 1.]);
const ACROSS: Part = Part::of(0, 620, [0.5, 0., 0.1, 1.]);
const DOWN_THE_WAY: Curve = Curve::Bezier([0.3, 0., 0.3, 1.]);
const TOP_UNCOVERED: Part = Part::of(260, 250, [0., 0., 1., 1.]);
const THE_FOOT_FOLLOWS: Duration = Duration::from_millis(480);
const LANDED: Part = Part::of(640, 120, [0.4, 0., 0.6, 1.]);
const OVER: Duration = Duration::from_millis(990);

/// Where the mark stands in the window the app opens with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkStands {
    /// Over the window, while what this device kept of its first screen is read.
    OverTheWindow,
    /// In the middle of a screen that has nothing to show.
    InTheMiddle,
    /// Where the network in use has its mark.
    InItsPlace,
    /// Nowhere: the screen has no place for it.
    Nowhere,
}

/// Whether the window the app opens with shows nothing of its first screen yet: this device reads what it kept of the
/// network, and the mark stands over it all ([`MarkStands::OverTheWindow`]), or nothing where its logo is still read.
pub fn opens_covered(shared: &Shared, reads: &Reads) -> bool {
    let session = reads.read(&shared.session).get();
    let is_logo_read = reads.read(&shared.known).get().worn_in(session) != Worn::Unread;
    let is_read = is_logo_read && !reads.read(&shared.rail).recalls();
    *reads.read(&shared.screen).get() == Screen::Desk && !is_read
}

/// Where the mark stands in the screen a window draws, said by what wears it there as it is laid out.
#[derive(Clone, Default)]
pub struct Landing {
    middle: Rc<Cell<Option<Bounds<Pixels>>>>,
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
}

fn said_to(at: &Rc<Cell<Option<Bounds<Pixels>>>>) -> AnyElement {
    let at = at.clone();
    canvas(move |bounds, _, _| at.set(Some(bounds)), |_, (), _, _| ())
        .absolute()
        .inset_0()
        .into_any_element()
}

impl Landing {
    pub fn at(&self, stands: MarkStands) -> Option<Bounds<Pixels>> {
        match stands {
            MarkStands::InTheMiddle => self.middle.get(),
            MarkStands::InItsPlace => self.place.get(),
            MarkStands::OverTheWindow | MarkStands::Nowhere => None,
        }
    }

    pub fn in_the_middle(&self) -> AnyElement {
        said_to(&self.middle)
    }

    pub fn in_its_place(&self) -> AnyElement {
        said_to(&self.place)
    }
}

/// The mark over the window the app opens with, until the mark in its screen is in its place.
pub struct OpeningMark {
    landing: Landing,
    stands: MarkStands,
    wears: Worn,
    began: Option<Instant>,
    way: Option<Way>,
    seen: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// The mark's way to where it stands now: from where it stood over the window with no `from`.
#[derive(Clone, Copy)]
struct Way {
    uncovered: Instant,
    set_off: Instant,
    from: Option<Bounds<Pixels>>,
}

impl Way {
    fn arrived(&self, now: Instant, still: bool) -> bool {
        still || now.saturating_duration_since(self.set_off) >= OVER
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    at: Bounds<Pixels>,
    mark: f32,
    landing_covered: bool,
}

fn covers(since: Option<Duration>, down: f32) -> f32 {
    let Some(since) = since else { return 1. };
    let later = THE_FOOT_FOLLOWS.mul_f32(down);
    1. - TOP_UNCOVERED.at(since.saturating_sub(later))
}

fn cover(since: Option<Duration>) -> [[f32; 2]; 2] {
    let reached = |after: Duration| {
        let into = since.unwrap_or_default().saturating_sub(after);
        (into.as_secs_f32() / THE_FOOT_FOLLOWS.as_secs_f32()).min(1.)
    };
    let clear = reached(TOP_UNCOVERED.after + TOP_UNCOVERED.lasts);
    let begun = reached(TOP_UNCOVERED.after);
    [[clear, begun], [begun, 1.]]
}

fn paint_cover(since: Option<Duration>, whole: Bounds<Pixels>, ground: Hsla, window: &mut Window) {
    let [band, hidden] = cover(since);
    let piece = |[from, to]: [f32; 2]| {
        let height = whole.size.height;
        Bounds::new(
            point(whole.origin.x, whole.origin.y + height * from),
            size(whole.size.width, height * (to - from)),
        )
    };
    if band[1] > band[0] {
        let edge = |down: f32| ground.opacity(covers(since, down));
        let clears = linear_gradient(
            180.,
            linear_color_stop(edge(band[0]), 0.),
            linear_color_stop(edge(band[1]), 1.),
        );
        window.paint_quad(fill(piece(band), clears));
    }
    if hidden[1] > hidden[0] {
        window.paint_quad(fill(piece(hidden), ground));
    }
}

fn drawn(since: Option<Duration>, stands: Bounds<Pixels>, lands: Option<Bounds<Pixels>>) -> Drawn {
    let Some(since) = since else {
        return Drawn {
            at: stands,
            mark: 1.,
            landing_covered: false,
        };
    };
    let Some(lands) = lands else {
        return Drawn {
            at: stands,
            mark: covers(Some(since), 0.5),
            landing_covered: false,
        };
    };
    let across = ACROSS.at(since);
    let down = DOWN_THE_WAY.at(across, ACROSS.lasts);
    let between = |from: Pixels, to: Pixels, way: f32| from + (to - from) * way;
    let (from, to) = (stands.center(), lands.center());
    let middle = point(between(from.x, to.x, across), between(from.y, to.y, down));
    let side = between(stands.size.width, lands.size.width, across);
    let landed = LANDED.at(since);
    Drawn {
        at: Bounds::centered_at(middle, size(side, side)),
        mark: 1. - landed,
        landing_covered: landed == 0.,
    }
}

impl OpeningMark {
    pub fn new(landing: Landing) -> Self {
        Self {
            landing,
            stands: MarkStands::OverTheWindow,
            wears: Worn::Unread,
            began: None,
            way: None,
            seen: Rc::default(),
        }
    }

    fn takes(&mut self, worn: &Worn, now: Instant, still: bool) {
        let on_its_way = (self.way.as_ref()).is_some_and(|way| !way.arrived(now, still));
        if !on_its_way {
            self.wears = worn.clone();
        }
    }

    fn goes_on(&mut self, stands: MarkStands, now: Instant, still: bool) -> bool {
        let stands = match (&self.way, &self.wears) {
            (None, Worn::Unread) => MarkStands::OverTheWindow,
            _ => stands,
        };
        let covers_again = self.way.is_some() && stands == MarkStands::OverTheWindow;
        if stands != self.stands && !covers_again {
            let from = match &self.way {
                None => None,
                Some(way) if !way.arrived(now, still) => self.seen.get(),
                Some(_) if stands == MarkStands::Nowhere => return false,
                Some(_) => match self.landing.at(self.stands) {
                    None => return false,
                    from => from,
                },
            };
            self.stands = stands;
            self.way = Some(Way {
                uncovered: self.way.map_or(now, |way| way.uncovered),
                set_off: now,
                from,
            });
        }
        let arrived = (self.way.as_ref()).is_some_and(|way| way.arrived(now, still));
        self.stands == MarkStands::InTheMiddle || !arrived
    }

    pub fn over(
        opening: &mut Option<Self>,
        stands: MarkStands,
        worn: &Worn,
        ground: Hsla,
        moves: bool,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let now = motion::now(cx);
        let still = !moves || motion::reduced(cx);
        opening.take_if(|this| {
            this.takes(worn, now, still);
            !this.goes_on(stands, now, still)
        });
        let this = opening.as_mut()?;
        let since = |then: Instant| now.saturating_duration_since(then);
        let drawn_out = match (&this.wears, still) {
            (Worn::Nothing, false) => DRAWN_OUT.at(since(*this.began.get_or_insert(now))),
            _ => 1.,
        };
        let (way, stands) = (this.way, this.stands);
        let left = way.map(|way| since(way.set_off));
        if way.is_some_and(|way| way.arrived(now, still)) {
            return None;
        }
        if drawn_out < 1. || way.is_some() {
            window.request_animation_frame();
        }
        let uncovered = way.map(|way| since(way.uncovered));
        let (landing, seen, wears) = (this.landing.clone(), this.seen.clone(), this.wears.clone());
        let painted = canvas(
            move |whole, window, cx| {
                let above = point(px(0.), px(ABOVE_THE_MIDDLE));
                let over_the_window =
                    Bounds::centered_at(whole.center() - above, size(px(STANDS), px(STANDS)));
                let from = way.and_then(|way| way.from).unwrap_or(over_the_window);
                let lands = landing.at(stands);
                let drawn = drawn(left, from, lands);
                seen.set((!whole.is_empty()).then_some(drawn.at));
                let mark = canvas(
                    |_, _, _| (),
                    move |_, (), window, _| wears.paint(drawn.at, drawn_out, window),
                );
                let mut mark = div()
                    .size_full()
                    .opacity(drawn.mark)
                    .child(mark.size_full())
                    .into_any_element();
                mark.prepaint_as_root(whole.origin, whole.size.into(), window, cx);
                (lands.filter(|_| drawn.landing_covered), mark)
            },
            move |whole, (covered, mut mark), window, cx| {
                paint_cover(uncovered, whole, ground, window);
                if let Some(covered) = covered {
                    window.paint_quad(fill(covered, ground));
                }
                mark.paint(window, cx);
            },
        )
        .size_full();
        let over = div().absolute().inset_0().child(painted);
        Some(match way {
            None => over.occlude().into_any_element(),
            Some(_) => over.into_any_element(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::KeptPicture;
    use super::*;
    use gpui_kit::{
        Context, Entity, Modifiers, Render, StatefulInteractiveElement as _, TestAppContext,
        VisualTestContext,
    };

    struct Screen {
        landing: Landing,
        opening: Option<OpeningMark>,
        stands: MarkStands,
        worn: Worn,
        moves: bool,
        pressed: usize,
    }

    impl Render for Screen {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let ground = gpui_kit::white();
            let over = OpeningMark::over(
                &mut self.opening,
                self.stands,
                &self.worn,
                ground,
                self.moves,
                window,
                cx,
            );
            let tile = div()
                .id("tile")
                .size(px(36.))
                .child(self.landing.in_its_place())
                .on_click(cx.listener(|this, _, _, _| this.pressed += 1));
            let middle = (self.stands == MarkStands::InTheMiddle).then(|| {
                div()
                    .absolute()
                    .left(px(200.))
                    .top(px(200.))
                    .size(px(84.))
                    .child(self.landing.in_the_middle())
            });
            (div().size_full())
                .child(tile)
                .children(middle)
                .children(over)
        }
    }

    fn opened(moves: bool, cx: &mut TestAppContext) -> (Entity<Screen>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_reduce_motion(false));
        let landing = Landing::default();
        cx.add_window_view(|_, _| Screen {
            opening: Some(OpeningMark::new(landing.clone())),
            landing,
            stands: MarkStands::OverTheWindow,
            worn: Worn::Nothing,
            moves,
            pressed: 0,
        })
    }

    fn asks_for_a_frame(cx: &mut VisualTestContext, later: u64) -> bool {
        cx.executor().advance_clock(Duration::from_millis(later));
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        asked > 0
    }

    fn stands(screen: &Entity<Screen>, stands: MarkStands, cx: &mut VisualTestContext) {
        screen.update(cx, |screen, cx| {
            screen.stands = stands;
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn wears(screen: &Entity<Screen>, shade: u8, cx: &mut VisualTestContext) {
        screen.update(cx, |screen, cx| {
            screen.worn = Worn::Picture(KeptPicture::of_shade(shade));
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn flies(screen: &Entity<Screen>, cx: &mut VisualTestContext) -> Option<Worn> {
        screen.read_with(cx, |screen, _| Some(screen.opening.as_ref()?.wears.clone()))
    }

    fn pictures(cx: &mut VisualTestContext) -> usize {
        cx.update(|window, _| window.painted_images().len())
    }

    fn arrives(cx: &mut VisualTestContext) {
        for _ in 0..10 {
            assert!(asks_for_a_frame(cx, 100));
        }
        let asks_there = asks_for_a_frame(cx, 100);
        assert!(!asks_there, "a mark that is there asked for a frame");
    }

    fn opens(screen: &Entity<Screen>, cx: &mut VisualTestContext) -> bool {
        screen.read_with(cx, |screen, _| screen.opening.is_some())
    }

    fn seen(screen: &Entity<Screen>, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
        screen.read_with(cx, |screen, _| screen.opening.as_ref()?.seen.get())
    }

    fn presses(screen: &Entity<Screen>, cx: &mut VisualTestContext) -> usize {
        cx.simulate_click(point(px(10.), px(10.)), Modifiers::none());
        screen.read_with(cx, |screen, _| screen.pressed)
    }

    #[gpui_kit::test]
    fn the_mark_rests_over_the_window_and_covers_no_press_on_its_way(cx: &mut TestAppContext) {
        let (screen, cx) = opened(true, cx);
        for _ in 0..5 {
            assert!(asks_for_a_frame(cx, 100), "its strip of tape is drawn out");
        }
        let asks_at_rest = asks_for_a_frame(cx, 5000);
        assert!(!asks_at_rest, "a standing mark asked for a frame");
        assert_eq!(presses(&screen, cx), 0, "what it covers took a press");

        stands(&screen, MarkStands::InItsPlace, cx);
        assert_eq!(presses(&screen, cx), 1, "the screen waited for the mark");
        arrives(cx);
        assert!(!opens(&screen, cx));
    }

    #[gpui_kit::test]
    fn a_screen_that_waits_for_its_node_takes_every_press_and_its_mark_goes_on_from_the_middle(
        cx: &mut TestAppContext,
    ) {
        let (screen, cx) = opened(true, cx);
        stands(&screen, MarkStands::InTheMiddle, cx);
        assert_eq!(presses(&screen, cx), 1, "the screen waited for the node");
        arrives(cx);
        assert!(opens(&screen, cx), "the screen's own mark stands for it");

        stands(&screen, MarkStands::OverTheWindow, cx);
        assert_eq!(presses(&screen, cx), 2, "the window was covered again");
        assert!(!asks_for_a_frame(cx, 100));

        let middle = screen.read_with(cx, |screen, _| screen.landing.at(MarkStands::InTheMiddle));
        assert!(middle.is_some());
        stands(&screen, MarkStands::InItsPlace, cx);
        assert_eq!(seen(&screen, cx), middle);
        assert_eq!(presses(&screen, cx), 3);
        arrives(cx);
        assert!(!opens(&screen, cx));
    }

    #[gpui_kit::test]
    fn a_mark_on_its_way_turns_from_where_it_is(cx: &mut TestAppContext) {
        let (screen, cx) = opened(true, cx);
        stands(&screen, MarkStands::InItsPlace, cx);
        for _ in 0..3 {
            assert!(asks_for_a_frame(cx, 100));
        }
        let on_its_way = seen(&screen, cx).expect("it was drawn").center();
        stands(&screen, MarkStands::InTheMiddle, cx);
        let turned = seen(&screen, cx).expect("it was drawn").center() - on_its_way;
        assert!(turned.magnitude() < 0.01, "it jumped by {turned:?}");
        stands(&screen, MarkStands::Nowhere, cx);
        arrives(cx);
        assert!(!opens(&screen, cx));
    }

    #[gpui_kit::test]
    fn a_mark_drawn_before_its_window_has_room_goes_from_the_middle_of_the_window(
        cx: &mut TestAppContext,
    ) {
        let (screen, cx) = opened(true, cx);
        cx.simulate_resize(Default::default());
        stands(&screen, MarkStands::InTheMiddle, cx);
        screen.update(cx, |screen, _| screen.stands = MarkStands::Nowhere);
        cx.simulate_resize(size(px(390.), px(844.)));
        cx.run_until_parked();
        let at = seen(&screen, cx).map(|seen| seen.center());
        assert_eq!(at, Some(point(px(195.), px(422. - ABOVE_THE_MIDDLE))));
    }

    #[gpui_kit::test]
    fn with_motion_off_the_mark_is_gone_as_the_first_screen_is_there(cx: &mut TestAppContext) {
        let (screen, cx) = opened(false, cx);
        assert!(!asks_for_a_frame(cx, 100));
        stands(&screen, MarkStands::InTheMiddle, cx);
        assert_eq!(presses(&screen, cx), 1);
        stands(&screen, MarkStands::InItsPlace, cx);
        assert!(!opens(&screen, cx));
        assert!(!asks_for_a_frame(cx, 100));
    }

    #[gpui_kit::test]
    fn a_networks_logo_stands_still_and_goes_all_the_way_as_it_set_off(cx: &mut TestAppContext) {
        let (screen, cx) = opened(true, cx);
        wears(&screen, 1, cx);
        assert_eq!(pictures(cx), 1, "over the window");
        asks_for_a_frame(cx, 0);
        assert!(
            !asks_for_a_frame(cx, 100),
            "a logo at rest asked for a frame"
        );

        stands(&screen, MarkStands::InTheMiddle, cx);
        for _ in 0..3 {
            assert!(asks_for_a_frame(cx, 100));
            assert_eq!(pictures(cx), 1);
        }
        wears(&screen, 2, cx);
        let of_shade = |shade: u8| Some(Worn::Picture(KeptPicture::of_shade(shade)));
        assert_eq!(
            flies(&screen, cx),
            of_shade(1),
            "it turned into another mid-way"
        );
        for _ in 0..8 {
            asks_for_a_frame(cx, 100);
        }
        assert_eq!(flies(&screen, cx), of_shade(2), "where it rests");

        stands(&screen, MarkStands::InItsPlace, cx);
        assert_eq!((pictures(cx), flies(&screen, cx)), (1, of_shade(2)));
        arrives(cx);
        assert!(!opens(&screen, cx));
    }

    #[gpui_kit::test]
    fn no_mark_is_shown_until_the_logo_this_device_kept_is_read(cx: &mut TestAppContext) {
        let (screen, cx) = opened(true, cx);
        screen.update(cx, |screen, cx| {
            (screen.worn, screen.stands) = (Worn::Unread, MarkStands::InItsPlace);
            cx.notify();
        });
        cx.run_until_parked();
        asks_for_a_frame(cx, 0);
        assert!(
            !asks_for_a_frame(cx, 100),
            "a covered window asked for a frame"
        );
        assert_eq!(pictures(cx), 0);
        assert_eq!(presses(&screen, cx), 0, "the window is covered until then");

        wears(&screen, 1, cx);
        assert_eq!(pictures(cx), 1);
        assert_eq!(presses(&screen, cx), 1);
        arrives(cx);
        assert!(!opens(&screen, cx));
    }

    #[test]
    fn the_mark_goes_from_the_middle_to_its_place_and_covers_it_until_it_lands() {
        let square = |x: f32, y: f32, side: f32| {
            Bounds::centered_at(point(px(x), px(y)), size(px(side), px(side)))
        };
        let (stands, lands) = (square(200., 300., 88.), square(26., 26., 36.));
        let at = |millis: u64| drawn(Some(Duration::from_millis(millis)), stands, Some(lands));
        let standing = drawn(None, stands, Some(lands));
        assert_eq!((standing.at, standing.mark), (stands, 1.));
        assert_eq!((at(0).at, at(0).mark), (stands, 1.));

        let on_its_way = at(300);
        assert!(on_its_way.at.center().x < px(200.) && on_its_way.at.center().x > px(26.));
        assert!(on_its_way.landing_covered, "the place shows a second mark");

        let landing = at(640);
        assert_eq!((landing.at, landing.mark), (lands, 1.));
        assert_eq!((at(760).mark, at(760).landing_covered), (0., false));

        let nowhere = drawn(Some(OVER), stands, None);
        assert_eq!((nowhere.at, nowhere.mark), (stands, 0.));
    }

    #[test]
    fn the_screen_is_uncovered_from_its_top_down() {
        let at = |millis: u64| Some(Duration::from_millis(millis));
        for (since, pieces) in [
            (None, [[0., 0.], [0., 1.]]),
            (at(260), [[0., 0.], [0., 1.]]),
            (Some(OVER), [[1., 1.], [1., 1.]]),
        ] {
            assert_eq!(cover(since), pieces, "{since:?}");
        }
        let [band, hidden] = cover(at(560));
        assert!(0. < band[0] && band[0] < band[1] && band[1] < 1.);
        assert_eq!([band[1], 1.], hidden);
        assert!(covers(at(560), band[0]) < 0.01 && covers(at(560), band[1]) > 0.99);
        assert_eq!((covers(None, 0.), covers(Some(OVER), 1.)), (1., 0.));
    }
}
