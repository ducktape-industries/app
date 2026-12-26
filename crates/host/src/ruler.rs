//! A ruler slid under a fixed line to pick one of a few numbers in order: it moves with the
//! pointer or the finger, the number under the line is picked and felt as it comes there, and let
//! go, or gone from the screen while it is pulled, the ruler settles on it.
use crate::a11y::Control as _;
use crate::locale::Words;
use crate::motion::{Curve, Motion, Tween, now, reduced};
use crate::theme::{hsla, palette};
use gpui_kit::{
    AccessibleAction, AnyElement, App, AppContext as _, Bounds, Context, CursorStyle,
    DispatchPhase, Div, Entity, FocusHandle, FontWeight, HitboxBehavior, Hsla,
    InteractiveElement as _, IntoElement as _, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, Role, Stateful, StatefulInteractiveElement as _,
    Styled as _, TouchDragEvent, TouchPhase, Window, canvas, div, fill, point, px, relative, size,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use view_wire::methods::Haptic;

const TALL: f32 = 74.;
pub const APART: f32 = 39.;
const PARTS: usize = 5;
const SEEN: f32 = 170.;
const SETTLES: Motion = Motion {
    duration: Duration::from_millis(220),
    curve: Curve::Decelerate,
    slides: true,
};

/// The numbers a ruler carries in order, and the place of the one picked.
#[derive(Clone, Copy)]
pub struct Marks {
    pub values: &'static [u64],
    pub at: usize,
}

/// What a ruler does with the place it picks.
pub type Picks = Rc<dyn Fn(usize, &mut App)>;

/// Where a ruler stands, kept by the screen that draws it, and the hand that pulls it, which whoever
/// waits for that hand to let go observes ([`Ruler::pull`]).
#[derive(Clone)]
pub struct Ruler {
    stand: Rc<RefCell<Stand>>,
    pull: Entity<Option<Pull>>,
}

#[derive(Default)]
struct Stand {
    at: Option<usize>,
    place: f32,
    settles: Option<Tween>,
    keys: Option<FocusHandle>,
}

pub struct Pull {
    x: Pixels,
    place: f32,
}

impl Stand {
    fn shows(&mut self, at: usize) {
        if self.at.is_none() {
            self.place = at as f32;
        }
        self.at = Some(at);
    }

    fn stands(&mut self, is_pulled: bool, cx: &App) -> f32 {
        let to = self.at.unwrap_or_default() as f32;
        let is_at_rest = is_pulled || self.place == to;
        if is_at_rest {
            self.settles = None;
            return self.place;
        }
        if reduced(cx) {
            self.place = to;
            return to;
        }
        let settles = match self.settles {
            Some(settles) if settles.to == to => settles,
            _ => Tween::between(self.place, to, SETTLES, cx),
        };
        let now = now(cx);
        self.settles = Some(settles).filter(|settles| !settles.done(now));
        self.place = settles.at(now);
        self.place
    }

    fn slide(&mut self, pull: &Pull, x: Pixels, count: usize) -> Option<usize> {
        let slid = f32::from(x - pull.x) / APART;
        self.place = (pull.place - slid).clamp(0., count.saturating_sub(1) as f32);
        let nearest = self.place.round() as usize;
        let picks = self.at != Some(nearest);
        self.at = Some(nearest);
        picks.then_some(nearest)
    }

    fn keys(&mut self, cx: &App) -> FocusHandle {
        let made = || cx.focus_handle().tab_stop(true);
        self.keys.get_or_insert_with(made).clone()
    }
}

struct OnScreen;

impl OnScreen {
    fn of(ruler: Ruler, window: &Window, cx: &mut Context<Self>) -> Self {
        let leaves = cx.on_release_in(window, move |_, window, cx| {
            if ruler.is_pulled(cx) {
                ruler.let_go(window, cx);
            }
        });
        leaves.detach();
        Self
    }
}

impl Ruler {
    pub fn new(cx: &mut App) -> Self {
        Self {
            stand: Default::default(),
            pull: cx.new(|_| None),
        }
    }

    /// Gives it the keys: for a control beside it that leaves the screen as it is pressed.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let keys = self.stand.borrow_mut().keys(cx);
        keys.focus(window, cx);
    }

    pub fn is_pulled(&self, cx: &App) -> bool {
        self.pull.read(cx).is_some()
    }

    pub fn pull(&self) -> &Entity<Option<Pull>> {
        &self.pull
    }

    fn take(&self, x: Pixels, window: &mut Window, cx: &mut App) {
        let place = {
            let mut stand = self.stand.borrow_mut();
            stand.settles = None;
            stand.place
        };
        self.pulls(Some(Pull { x, place }), window, cx);
    }

    fn let_go(&self, window: &mut Window, cx: &mut App) {
        self.pulls(None, window, cx);
    }

    fn pulls(&self, pull: Option<Pull>, window: &mut Window, cx: &mut App) {
        self.pull.update(cx, |held, cx| {
            *held = pull;
            cx.notify();
        });
        window.refresh();
    }

    fn slide(&self, x: Pixels, count: usize, cx: &App) -> Option<usize> {
        let pull = self.pull.read(cx).as_ref()?;
        self.stand.borrow_mut().slide(pull, x, count)
    }

    pub fn drawn(
        &self,
        id: &'static str,
        name: Words,
        marks: Marks,
        picks: Picks,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        let Marks { values, at } = marks;
        let (place, settles, focus) = {
            let is_pulled = self.is_pulled(cx);
            let mut stand = self.stand.borrow_mut();
            stand.shows(at);
            let place = stand.stands(is_pulled, cx);
            (place, stand.settles.is_some(), stand.keys(cx))
        };
        if settles {
            window.request_animation_frame();
        }
        let palette = palette(cx);
        let ink = hsla(palette.foreground);
        let last = values.len().saturating_sub(1);
        let number = |at: usize| values.get(at).copied().unwrap_or_default() as f64;
        let (keys, more, fewer) = (picks.clone(), picks.clone(), picks.clone());
        let control = div().id(id).control(Role::Slider, name).track_focus(&focus);
        let control = crate::a11y::keyboard(control, ink)
            .aria_numeric_value(number(at))
            .aria_min_numeric_value(number(0))
            .aria_max_numeric_value(number(last))
            .on_a11y_action(AccessibleAction::Increment, move |_, _, cx| {
                more((at + 1).min(last), cx)
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, _, cx| {
                fewer(at.saturating_sub(1), cx)
            })
            .on_key_down(move |event, _, cx| {
                let to = match event.keystroke.key.as_str() {
                    _ if event.keystroke.modifiers.modified() => return,
                    "right" | "up" => (at + 1).min(last),
                    "left" | "down" => at.saturating_sub(1),
                    "home" => 0,
                    "end" => last,
                    _ => return,
                };
                cx.stop_propagation();
                if to != at {
                    keys(to, cx);
                }
            });
        let line = div().absolute().left(relative(0.5)).bottom_0();
        control
            .relative()
            .overflow_hidden()
            .w_full()
            .h(px(TALL))
            .border_1()
            .border_color(hsla(palette.border))
            .bg(hsla(palette.surface))
            .cursor(CursorStyle::ResizeLeftRight)
            .child(strip(place, values, ink, hsla(palette.muted)))
            .child(
                (line.ml(px(-1.25)).w(px(2.5)).h(px(40.)))
                    .rounded(px(1.))
                    .bg(hsla(palette.danger)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .left_0()
                    .right_0()
                    .text_center()
                    .text_size(px(20.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .children(values.get(at).map(u64::to_string)),
            )
            .child(self.hears(values.len(), picks))
    }

    fn hears(&self, count: usize, picks: Picks) -> AnyElement {
        let (ruler, stood) = (self.clone(), self.clone());
        canvas(
            move |bounds, window, cx| {
                window.use_keyed_state("on-screen", cx, |window, cx| {
                    OnScreen::of(stood, window, cx)
                });
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |_, hitbox, window, _| {
                let slides = {
                    let ruler = ruler.clone();
                    move |x: Pixels, window: &mut Window, cx: &mut App| {
                        if let Some(at) = ruler.slide(x, count, cx) {
                            crate::haptics::play(Haptic::Tick);
                            picks(at, cx);
                        }
                        window.refresh();
                    }
                };
                let (over, takes) = (hitbox.clone(), ruler.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let starts = event.button == MouseButton::Left
                        && phase.bubble()
                        && over.is_hovered(window);
                    if starts {
                        takes.take(event.position.x, window, cx);
                    }
                });
                let (moves, follows) = (ruler.clone(), slides.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    let follows_it = phase == DispatchPhase::Capture && moves.is_pulled(cx);
                    if !follows_it {
                        return;
                    }
                    match event.pressed_button {
                        Some(MouseButton::Left) => follows(event.position.x, window, cx),
                        _ => moves.let_go(window, cx),
                    }
                });
                let lets_go = ruler.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    let ends = event.button == MouseButton::Left
                        && phase == DispatchPhase::Capture
                        && lets_go.is_pulled(cx);
                    if ends {
                        lets_go.let_go(window, cx);
                    }
                });
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    match event.phase {
                        TouchPhase::Started => {
                            let takes_it = hitbox.is_hovered(window) && !window.default_prevented();
                            if !takes_it {
                                return;
                            }
                            window.prevent_default();
                            cx.stop_propagation();
                            ruler.take(event.position.x, window, cx);
                        }
                        TouchPhase::Moved if ruler.is_pulled(cx) => {
                            slides(event.position.x, window, cx)
                        }
                        TouchPhase::Ended | TouchPhase::Cancelled if ruler.is_pulled(cx) => {
                            ruler.let_go(window, cx)
                        }
                        _ => {}
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

fn seen(x: f32) -> f32 {
    (1. - x.abs() / SEEN).max(0.).powf(0.8)
}

fn strip(place: f32, values: &'static [u64], ink: Hsla, muted: Hsla) -> Div {
    let ticks = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let middle = bounds.center().x;
            for tick in 0..=values.len().saturating_sub(1) * PARTS {
                let x = (tick as f32 / PARTS as f32 - place) * APART;
                let (tall, colour) = match tick % PARTS {
                    0 => (26., ink),
                    _ => (16., muted),
                };
                let at = Bounds {
                    origin: point(middle + px(x - 0.75), bounds.bottom() - px(tall)),
                    size: size(px(1.5), px(tall)),
                };
                if seen(x) > 0. {
                    window.paint_quad(fill(at, colour.opacity(seen(x))));
                }
            }
        },
    );
    let labels = values.iter().enumerate().filter_map(|(at, value)| {
        let x = (at as f32 - place) * APART;
        let clear_of_the_number = ((x.abs() - 20.) / 12.).clamp(0., 1.);
        let strength = seen(x) * clear_of_the_number;
        let label = div()
            .absolute()
            .top(px(10.))
            .left(relative(0.5))
            .ml(px(x - 15.))
            .w(px(30.))
            .text_center()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(muted.opacity(strength))
            .child(value.to_string());
        (strength > 0.).then(|| label.into_any_element())
    });
    div()
        .absolute()
        .inset_0()
        .child(ticks.absolute().size_full())
        .children(labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing(at: usize) -> Stand {
        let mut stand = Stand::default();
        stand.shows(at);
        stand
    }

    #[test]
    fn a_ruler_picks_each_number_as_it_comes_under_the_line() {
        let mut stand = standing(3);
        let pull = Pull {
            x: px(100.),
            place: 3.,
        };
        assert_eq!(stand.slide(&pull, px(90.), 12), None);
        assert_eq!(stand.slide(&pull, px(100. - APART * 0.6), 12), Some(4));
        assert_eq!(stand.slide(&pull, px(100. - APART * 0.9), 12), None);
        assert_eq!(stand.slide(&pull, px(100. + APART), 12), Some(2));
        assert_eq!(
            stand.slide(&pull, px(1000.), 12),
            Some(0),
            "it stops at its first"
        );
        assert_eq!(
            stand.slide(&pull, px(-1000.), 12),
            Some(11),
            "and at its last"
        );
    }

    #[gpui_kit::test]
    fn a_ruler_let_go_between_two_settles_and_rests(cx: &mut gpui_kit::TestAppContext) {
        let mut stand = standing(3);
        let pull = Pull {
            x: px(100.),
            place: 3.,
        };
        stand.slide(&pull, px(100. - APART * 0.6), 12);
        let held = cx.update(|cx| stand.stands(true, cx));
        assert!((held - 3.6).abs() < 0.01, "under a finger it holds");
        cx.update(|cx| stand.stands(false, cx));
        cx.executor().advance_clock(SETTLES.duration / 2);
        let midway = cx.update(|cx| stand.stands(false, cx));
        assert!(midway > 3.6 && midway < 4., "{midway}");
        assert!(stand.settles.is_some());
        cx.executor().advance_clock(SETTLES.duration);
        assert_eq!(cx.update(|cx| stand.stands(false, cx)), 4.);
        assert!(stand.settles.is_none(), "a ruler at rest asks for no frame");
    }

    #[gpui_kit::test]
    fn a_number_picked_elsewhere_moves_the_ruler_there(cx: &mut gpui_kit::TestAppContext) {
        let mut stand = standing(3);
        stand.shows(5);
        cx.update(|cx| {
            assert_eq!(stand.stands(false, cx), 3.);
            cx.set_reduce_motion(true);
            assert_eq!(
                stand.stands(false, cx),
                5.,
                "Reduce Motion goes there at once"
            );
        });
    }

    #[gpui_kit::test]
    fn a_ruler_drawn_first_stands_still(cx: &mut gpui_kit::TestAppContext) {
        let mut stand = standing(7);
        cx.update(|cx| assert_eq!(stand.stands(false, cx), 7.));
        assert!(stand.settles.is_none());
    }

    struct Sizes {
        ruler: Ruler,
        is_open: bool,
    }

    impl Sizes {
        fn of(ruler: &Ruler) -> Self {
            Self {
                ruler: ruler.clone(),
                is_open: true,
            }
        }
    }

    impl gpui_kit::Render for Sizes {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            const VALUES: &[u64] = &[13, 14, 15];
            let marks = Marks {
                values: VALUES,
                at: 0,
            };
            let name = Words::as_is("Text size");
            let ruler = &self.ruler;
            let drawn = || ruler.drawn("text-size", name, marks, Rc::new(|_, _| {}), window, cx);
            div().size_full().children(self.is_open.then(drawn))
        }
    }

    #[gpui_kit::test]
    fn a_pull_ends_where_the_ruler_leaves_the_screen(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let ruler = cx.update(Ruler::new);
        let shown = Sizes::of(&ruler);
        let window = cx.open_window(size(px(390.), px(TALL)), |_, _| shown);
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        let at = point(px(200.), px(40.));
        native.simulate_mouse_down(at, MouseButton::Left, Default::default());
        native.update(crate::render::draw_frame);
        native.update(|_, cx| assert!(ruler.is_pulled(cx), "drawn again, it is still held"));
        let closes = |sizes: &mut Sizes, _: &mut Window, cx: &mut Context<Sizes>| {
            sizes.is_open = false;
            cx.notify();
        };
        window.update(&mut native, closes).unwrap();
        native.update(crate::render::draw_frame);
        native.update(|_, cx| assert!(!ruler.is_pulled(cx)));
    }

    #[gpui_kit::test]
    fn a_number_that_comes_under_the_line_is_felt(cx: &mut gpui_kit::TestAppContext) {
        use crate::contract::testing::haptics_played_for_test;
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(390.), px(TALL)), |_, cx| Sizes::of(&Ruler::new(cx)));
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let (at, still) = (|x: f32| point(px(x), px(40.)), Default::default());
        native.update(crate::render::draw_frame);
        haptics_played_for_test();
        native.simulate_mouse_down(at(200.), MouseButton::Left, still);
        native.simulate_mouse_move(at(190.), MouseButton::Left, still);
        assert!(haptics_played_for_test().is_empty());
        native.simulate_mouse_move(at(170.), MouseButton::Left, still);
        assert_eq!(haptics_played_for_test(), [Haptic::Tick]);
    }
}
