//! The mark a press leaves on a node (`wire::Ripple`): a disc of its style's background
//! that spreads over the node from where it was pressed and fades as it goes.
use super::boundary::Lowering;
use super::moving::{bezier, easing, motion_key, solid};
use super::*;
use gpui_kit::{
    AbsoluteLength, Animation, AnimationClock, AnimationExt as _, AnyElement, Bounds, Corners,
    CornersRefinement, Hsla, InteractiveElement, MouseButton, MouseDownEvent, ParentElement,
    PathBuilder, Pixels, Point, StyleRefinement, canvas, div, point, px,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const FIRST_RADIUS: f32 = 14.;
const SPREAD_BY: f32 = 0.82;
const FADES_FROM: f32 = 0.34;
const FADE: [f32; 4] = [0.4, 0., 0.8, 0.6];
const ROUND: usize = 72;
const CORNER: usize = 8;

type Spot = [f32; 2];

struct Ripple {
    number: u64,
    pressed: Point<Pixels>,
    from: Rc<Cell<Option<Point<Pixels>>>>,
    gone: Rc<Cell<bool>>,
    clock: AnimationClock,
    drawn: bool,
}

/// The press the next drawing begins a ripple for: the innermost node that takes its click has it.
#[derive(Default)]
pub(super) struct Presses {
    waiting: Option<Press>,
    beginning: Option<Press>,
    made: u64,
}

/// A press, and the node that ripples for it: none where what took it has no ripple.
struct Press {
    at: Point<Pixels>,
    ripples: Option<u64>,
}

/// The ripples on what one owner of the tree draws, by the node each is on.
#[derive(Default)]
pub(super) struct Ripples(HashMap<u64, Ripple>);

impl Presses {
    pub(super) fn begin(&mut self) {
        self.beginning = self.waiting.take();
    }

    pub(super) fn take(&mut self, at: Point<Pixels>, ripples: Option<u64>) -> bool {
        let taken_within = self.waiting.as_ref().is_some_and(|press| press.at == at);
        if !taken_within {
            self.waiting = Some(Press { at, ripples });
        }
        !taken_within && ripples.is_some()
    }

    fn begins(&mut self, on: u64) -> Option<Ripple> {
        let press = (self.beginning).take_if(|press| press.ripples == Some(on))?;
        self.made += 1;
        Some(Ripple {
            number: self.made,
            pressed: press.at,
            from: Rc::default(),
            gone: Rc::default(),
            clock: AnimationClock::default(),
            drawn: false,
        })
    }
}

impl Ripples {
    pub(super) fn begin(&mut self) {
        (self.0).retain(|_, ripple| std::mem::take(&mut ripple.drawn) && !ripple.gone.get());
    }

    #[cfg(test)]
    pub(super) fn spreading(&self) -> Vec<Point<Pixels>> {
        let on = self.0.values().filter(|ripple| !ripple.gone.get());
        on.filter_map(|ripple| ripple.from.get()).collect()
    }
}

impl Ripple {
    fn draw(
        &self,
        colour: Hsla,
        corners: CornersRefinement<AbsoluteLength>,
        timing: &wire::Timing,
    ) -> AnyElement {
        let spreads = easing(&timing.curve);
        let lasts = Duration::from_millis(u64::from(timing.duration_ms.max(1)));
        let (pressed, from, gone) = (self.pressed, self.from.clone(), self.gone.clone());
        div()
            .absolute()
            .inset_0()
            .with_animation(
                ElementId::NamedInteger("ripple".into(), self.number),
                Animation::new(lasts),
                move |over, t| {
                    if t >= 1. {
                        gone.set(true);
                        return over;
                    }
                    let faded = ((t - FADES_FROM) / (1. - FADES_FROM)).max(0.);
                    let colour = colour.opacity(1. - bezier(FADE, faded));
                    let spread = spreads((t / SPREAD_BY).min(1.));
                    let (from, corners) = (from.clone(), corners.clone());
                    let disc = canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let centre = from.get().unwrap_or(pressed - bounds.origin);
                            from.set(Some(centre));
                            let corners = rounded(&corners, bounds, window.rem_size());
                            let mut path = PathBuilder::fill();
                            path.add_polygon(&disc(bounds, corners, centre, spread), true);
                            if let Ok(disc) = path.build() {
                                window.paint_path(disc, colour);
                            }
                        },
                    );
                    over.child(disc.moving_along().size_full())
                },
            )
            .on_clock(&self.clock)
            .into_any_element()
    }
}

pub(super) fn takes_presses(
    cx: &Context<ViewTree>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    cx.listener(|this, press: &MouseDownEvent, _, _| {
        this.motions.presses.take(press.position, None);
    })
}

impl ViewTree {
    pub(super) fn takes_its_presses<E: InteractiveElement>(
        &self,
        mut element: E,
        ripples: bool,
        cx: &Context<Self>,
    ) -> E {
        let path = self.authored_path.clone();
        let id = (element.interactivity().element_id.as_ref()).filter(|_| ripples);
        let ripples = id.map(|id| motion_key(&path, id));
        element.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, press: &MouseDownEvent, _, cx| {
                if this.motions.presses.take(press.position, ripples) {
                    this.touch(&path, cx);
                }
            }),
        )
    }

    pub(super) fn rippled<E: ParentElement>(
        &mut self,
        element: E,
        native_id: &ElementId,
        mark: &wire::Ripple,
        look: &StyleRefinement,
    ) -> E {
        if self.lowering == Lowering::Measured {
            return element;
        }
        let on = motion_key(&self.authored_path, native_id);
        let spreads = (mark.style)
            .map(|style| super::interactivity::drawn(&self.styles, style, self.text_scale));
        let colour = spreads.and_then(|style| solid(&style.background));
        let begins = self.motions.presses.begins(on);
        let mut owned = self.owned();
        let ripples = &mut owned.played.ripples.0;
        if let Some(ripple) = begins {
            ripples.insert(on, ripple);
        }
        match ripples.get_mut(&on).zip(colour) {
            Some((ripple, colour)) => {
                ripple.drawn = true;
                element.child(ripple.draw(colour, look.corner_radii.clone(), &mark.timing))
            }
            None => element,
        }
    }
}

fn rounded(
    corners: &CornersRefinement<AbsoluteLength>,
    bounds: Bounds<Pixels>,
    rem: Pixels,
) -> Corners<f32> {
    let most = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
    let radius = |corner: &Option<AbsoluteLength>| {
        corner.map_or(0., |corner| f32::from(corner.to_pixels(rem)).min(most))
    };
    Corners {
        top_left: radius(&corners.top_left),
        top_right: radius(&corners.top_right),
        bottom_right: radius(&corners.bottom_right),
        bottom_left: radius(&corners.bottom_left),
    }
}

fn arc(
    centre: Spot,
    radius: f32,
    from: f32,
    sweep: f32,
    parts: usize,
) -> impl Iterator<Item = Spot> {
    (0..=parts).map(move |part| {
        let angle = from + sweep * part as f32 / parts as f32;
        [
            centre[0] + radius * angle.cos(),
            centre[1] + radius * angle.sin(),
        ]
    })
}

fn outline(wide: f32, tall: f32, corners: Corners<f32>) -> Vec<Spot> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let Corners {
        top_left: a,
        top_right: b,
        bottom_right: c,
        bottom_left: d,
    } = corners;
    arc([a, a], a, PI, FRAC_PI_2, CORNER)
        .chain(arc([wide - b, b], b, -FRAC_PI_2, FRAC_PI_2, CORNER))
        .chain(arc([wide - c, tall - c], c, 0., FRAC_PI_2, CORNER))
        .chain(arc([d, tall - d], d, FRAC_PI_2, FRAC_PI_2, CORNER))
        .collect()
}

fn within(shape: Vec<Spot>, outline: &[Spot]) -> Vec<Spot> {
    let sides = outline.iter().zip(outline.iter().cycle().skip(1));
    sides.fold(shape, |shape, (a, b)| {
        let inside = |p: Spot| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        let next = shape.iter().cycle().skip(1);
        let mut kept = Vec::with_capacity(shape.len() + 1);
        for (from, to) in shape.iter().zip(next) {
            let (here, there) = (inside(*from), inside(*to));
            if here >= 0. {
                kept.push(*from);
            }
            if (here >= 0.) != (there >= 0.) {
                let t = here / (here - there);
                kept.push([
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                ]);
            }
        }
        kept
    })
}

fn disc(
    bounds: Bounds<Pixels>,
    corners: Corners<f32>,
    centre: Point<Pixels>,
    spread: f32,
) -> Vec<Point<Pixels>> {
    let (wide, tall) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let centre = [f32::from(centre.x), f32::from(centre.y)];
    let farthest = (centre[0].max(wide - centre[0])).hypot(centre[1].max(tall - centre[1]));
    let radius = FIRST_RADIUS + (farthest - FIRST_RADIUS).max(0.) * spread;
    let round = arc(centre, radius, 0., std::f32::consts::TAU, ROUND)
        .take(ROUND)
        .collect();
    let spots = within(round, &outline(wide, tall, corners));
    (spots.into_iter())
        .map(|[x, y]| bounds.origin + point(px(x), px(y)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn button() -> Bounds<Pixels> {
        Bounds {
            origin: point(px(100.), px(50.)),
            size: size(px(80.), px(40.)),
        }
    }

    fn around(spots: &[Point<Pixels>]) -> Bounds<Pixels> {
        let first = Bounds::new(spots[0], Default::default());
        let point = |at: &Point<Pixels>| Bounds::new(*at, Default::default());
        (spots.iter().map(point)).fold(first, |around, spot| around.union(&spot))
    }

    #[test]
    fn a_ripple_starts_round_where_it_was_pressed() {
        let pressed = point(px(40.), px(20.));
        let around = around(&disc(button(), Corners::default(), pressed, 0.));
        let near = |a: Pixels, b: f32| (f32::from(a) - b).abs() < 0.1;
        assert!(near(around.origin.x, 126.) && near(around.origin.y, 56.));
        assert!(near(around.size.width, 28.) && near(around.size.height, 28.));
    }

    #[test]
    fn a_ripple_that_has_spread_fills_the_node_and_stays_within_its_corners() {
        let corners = Corners {
            top_left: 10.,
            top_right: 10.,
            bottom_right: 10.,
            bottom_left: 10.,
        };
        let spots = disc(button(), corners, point(px(4.), px(4.)), 1.);
        let bounds = around(&spots);
        assert!(
            (f32::from(bounds.size.width) - 80.).abs() < 0.1,
            "{bounds:?}"
        );
        assert!(
            (f32::from(bounds.size.height) - 40.).abs() < 0.1,
            "{bounds:?}"
        );
        let corner = |at: &Point<Pixels>| at.x < px(102.) && at.y < px(52.);
        assert!(!spots.iter().any(corner));
    }

    #[test]
    fn a_press_outside_the_node_paints_nothing_there() {
        let far = point(px(-40.), px(20.));
        assert!(disc(button(), Corners::default(), far, 0.).is_empty());
    }
}
