//! A node's declared motion (`wire::Motion`) on gpui's own animation: its look, scale and turn
//! eased from the ones it had, its place from the one it had on the same ground (its tree, page or
//! sheet, which carries it when the host moves that whole), and what leaves as an inert ghost.
use super::*;
use gpui_kit::{
    AbsoluteLength, Animation, AnimationElement, AnimationExt as _, AnyElement, App, Bounds,
    DefiniteLength, ElementId, Fill, GlobalElementId, Hsla, InspectorElementId, IntoElement,
    LayoutId, Length, MotionRound, PaintMotion, PaintPose, Pixels, PlayedExt as _, Point,
    Refineable as _, Rgba, ScaledPixels, StyleRefinement, Styled, Window, canvas, div, ease_in_out,
    point, px,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

type Places = Rc<RefCell<HashMap<AuthoredPath, Placed>>>;
type Pane = Rc<Cell<Option<Point<Pixels>>>>;
type Ground = Rc<Cell<Bounds<Pixels>>>;

const STILL: wire::Timing = wire::Timing {
    duration_ms: 1,
    delay_ms: 0,
    curve: wire::Curve {
        bezier: None,
        spring_damping: None,
        steps: None,
    },
};

const UNTURNED: [f32; 2] = [1., 0.];
const SETTLED_DECAY: f32 = 7.;
const BISECTIONS: u32 = 24;

pub(super) type Shown = Rc<Cell<f32>>;

struct Arrival {
    last: u64,
    shown: Shown,
}

pub(super) fn fades_in<E: Styled + IntoElement + 'static>(picture: E, shown: Shown) -> AnyElement {
    let fade = Animation::new(crate::motion::FADE.duration).with_easing(ease_in_out);
    picture
        .with_animation(host_id("arrival"), fade, move |picture, now| {
            shown.set(match now < shown.get() {
                true => 1.,
                false => now,
            });
            picture.opacity(shown.get())
        })
        .into_any_element()
}

#[derive(Default)]
pub(super) struct Moving {
    seen: HashMap<(AuthoredPath, ElementId), Seen>,
    arrivals: HashMap<(AuthoredPath, u64), Arrival>,
    places: Places,
    ghosts: Vec<Ghost>,
    pane: Pane,
    ground: Ground,
    walk: u64,
    drawn_before: bool,
    ghosts_made: u64,
    pressed: Option<u64>,
}

struct Seen {
    look: Arc<StyleRefinement>,
    looks: Track<Play>,
    places: Track<Slide>,
    last: u64,
    pressed: bool,
}

struct Track<P> {
    play: Option<P>,
    generation: u64,
}

struct Slide {
    from: Point<Pixels>,
    timing: wire::Timing,
}

struct Play {
    from: Arc<StyleRefinement>,
    by: [f32; 2],
    turn: [f32; 2],
    timing: wire::Timing,
    reached: Rc<Cell<f32>>,
}

struct Pose {
    look: Arc<StyleRefinement>,
    by: [f32; 2],
    turn: [f32; 2],
}

#[derive(Clone, Copy)]
struct Placed {
    seen: Bounds<Pixels>,
    laid: Point<Pixels>,
    ground: Bounds<Pixels>,
    moved: Option<Point<Pixels>>,
}

struct Ghost {
    node: wire::Node,
    styles: super::DrawnStyles,
    path: AuthoredPath,
    at: Bounds<Pixels>,
    pose: StyleRefinement,
    by: [f32; 2],
    turn: [f32; 2],
    timing: wire::Timing,
    id: u64,
    done: Rc<Cell<bool>>,
}

struct Place {
    path: AuthoredPath,
    layout: bool,
    ground: Ground,
    places: Places,
}

struct Shifted<E> {
    child: Option<E>,
    drawn: Option<AnyElement>,
    by: [f32; 2],
    turn: [f32; 2],
    slid: Point<Pixels>,
    at: Point<Pixels>,
    place: Option<Place>,
    ends: Option<Rc<Cell<bool>>>,
}

struct Swing {
    from: Arc<StyleRefinement>,
    to: Arc<StyleRefinement>,
    by_from: [f32; 2],
    by_to: [f32; 2],
    turn_from: [f32; 2],
    turn_to: [f32; 2],
}

/// A repeat, which stands for as long as what it tells of: gpui's scene plays it, so the pane
/// it stands in never renders for it. What it plays and what rests is `view-wire`'s contract
/// (its README, level 88): opacity, a solid colour the node itself sets, wherever the node and
/// what it holds paint that colour, translate, scale, turn, and an inset in fractions of a side
/// in fractions. The node is painted at the higher of its two opacities, which the pose scales.
struct Painted {
    opacity: [f32; 2],
    colors: Vec<(Hsla, Hsla)>,
    by: [f32; 2],
    by_own: [f32; 2],
    turn: [f32; 2],
    timing: wire::Timing,
    alternate: bool,
}

impl Moving {
    pub(super) fn begin(&mut self) {
        let walk = self.walk;
        self.seen.retain(|_, seen| seen.last == walk);
        self.arrivals
            .retain(|_, arrival| arrival.last == walk && arrival.shown.get() < 1.);
        self.ghosts.retain(|ghost| !ghost.done.get());
        self.drawn_before = walk > 0;
        self.walk += 1;
    }

    pub(super) fn picture_waits(&mut self, at: &AuthoredPath, hash: u64) {
        let arrival = Arrival {
            last: self.walk,
            shown: Shown::default(),
        };
        self.arrivals.insert((at.clone(), hash), arrival);
    }

    pub(super) fn picture_arrives(&mut self, at: &AuthoredPath, hash: u64) -> Option<Shown> {
        let arrival = self.arrivals.get_mut(&(at.clone(), hash))?;
        arrival.last = self.walk;
        Some(arrival.shown.clone())
    }

    #[cfg(test)]
    pub(super) fn arriving(&self) -> Vec<f32> {
        let arrivals = self.arrivals.values();
        arrivals.map(|arrival| arrival.shown.get()).collect()
    }

    pub(super) fn pane_mark(&self) -> impl IntoElement + use<> {
        self.mark(Some(self.pane.clone()))
    }

    pub(super) fn ground_mark(&self) -> impl IntoElement + use<> {
        self.mark(None)
    }

    fn mark(&self, pane: Option<Pane>) -> impl IntoElement + use<> {
        let ground = self.ground.clone();
        canvas(
            move |bounds, window, _| {
                ground.set(laid_box(bounds, window));
                if let Some(pane) = pane {
                    pane.set(Some(bounds.origin));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn arrived(
        &mut self,
        was: &wire::Node,
        now: &wire::Node,
        carried: Vec<AuthoredPath>,
        styles: &super::DrawnStyles,
        scale: Option<f32>,
    ) {
        let mut kept = HashSet::new();
        super::walk_authored_paths(now, None, &mut Vec::new(), &mut |node, path| {
            if node.identity().is_some() {
                kept.insert(path.clone());
            }
        });
        let places = self.places.clone();
        let mut places = places.borrow_mut();
        let mut gone = carried;
        let ghosts = &mut self.ghosts;
        let made = &mut self.ghosts_made;
        super::walk_authored_paths(was, None, &mut Vec::new(), &mut |node, path| {
            let exit = node
                .interactivity()
                .and_then(|interactivity| interactivity.motion.as_deref())
                .and_then(|motion| motion.exit.as_ref());
            let Some(exit) = exit else {
                return;
            };
            let identified = node.identity().is_some();
            let stays = kept.contains(path);
            let goes_with_another = gone.iter().any(|whole| path.starts_with(whole));
            let leaves = identified && !stays && !goes_with_another;
            let Some(placed) = places.get(path).filter(|_| leaves) else {
                return;
            };
            let mut node = node.clone();
            inert(&mut node);
            let pose = exit
                .pose
                .style
                .map(|id| super::interactivity::drawn(styles, id, scale))
                .unwrap_or_default();
            *made += 1;
            gone.push(path.clone());
            ghosts.push(Ghost {
                node,
                styles: styles.clone(),
                path: path.clone(),
                at: placed.seen,
                pose,
                by: exit.pose.translate.unwrap_or_default(),
                turn: turn_of(&exit.pose),
                timing: exit.timing.clone(),
                id: *made,
                done: Default::default(),
            });
        });
        places.retain(|path, _| kept.contains(path));
    }

    fn take_moved(&self, path: &AuthoredPath) -> Option<Point<Pixels>> {
        let mut places = self.places.borrow_mut();
        places.get_mut(path).and_then(|placed| placed.moved.take())
    }
}

impl<P> Track<P> {
    fn begins(play: Option<P>) -> Self {
        Self {
            play,
            generation: 0,
        }
    }

    fn next(self, begins: Option<P>) -> Self {
        match begins {
            Some(play) => Self {
                play: Some(play),
                generation: self.generation + 1,
            },
            None => self,
        }
    }
}

impl Play {
    fn new(from: Pose, timing: wire::Timing) -> Self {
        Self {
            from: from.look,
            by: from.by,
            turn: from.turn,
            timing,
            reached: Rc::default(),
        }
    }

    fn drawn(&self, to: &StyleRefinement) -> Pose {
        let t = self.reached.get();
        let mut look = to.clone();
        ease_into(&mut look, &self.from, to, t);
        Pose {
            look: Arc::new(look),
            by: self.by.map(|by| mix(by, 0., t)),
            turn: [
                mix(self.turn[0], UNTURNED[0], t),
                mix(self.turn[1], UNTURNED[1], t),
            ],
        }
    }
}

impl Seen {
    fn drawn(&self) -> Pose {
        match &self.looks.play {
            Some(play) => play.drawn(&self.look),
            None => Pose {
                look: self.look.clone(),
                by: [0.; 2],
                turn: UNTURNED,
            },
        }
    }

    fn next(
        self,
        look: &Arc<StyleRefinement>,
        motion: &wire::Motion,
        moved: Option<Point<Pixels>>,
        walk: u64,
        pressed: bool,
    ) -> Seen {
        let changed = *self.look != **look;
        let slide = (motion.layout.clone().zip(moved)).map(|(timing, from)| Slide { from, timing });
        let timing = match self.pressed != pressed {
            true => motion.press.clone().or_else(|| motion.change.clone()),
            false => motion.change.clone(),
        };
        let play = (timing.filter(|_| changed)).map(|timing| Play::new(self.drawn(), timing));
        Seen {
            look: look.clone(),
            looks: self.looks.next(play),
            places: self.places.next(slide),
            last: walk,
            pressed,
        }
    }
}

impl ViewTree {
    pub(super) fn moving<E: IntoElement + Styled + 'static>(
        &mut self,
        element: E,
        native_id: &ElementId,
        identified: bool,
        motion: Option<&wire::Motion>,
        active: Option<wire::StyleId>,
        look: &Arc<StyleRefinement>,
    ) -> AnyElement {
        let Some(motion) = motion else {
            return element.into_any_element();
        };
        let path = self.authored_path.clone();
        let mut element = element;
        let pressed =
            motion.press.is_some() && self.motions.pressed == Some(motion_key(&path, native_id));
        let look = match active.filter(|_| pressed) {
            Some(style) => {
                let lit = super::interactivity::drawn(&self.styles, style, self.text_scale);
                element.style().refine(&lit);
                let mut look = (**look).clone();
                look.refine(&lit);
                Arc::new(look)
            }
            None => look.clone(),
        };
        let look = &look;
        let place = identified.then(|| Place {
            path: path.clone(),
            layout: motion.layout.is_some(),
            ground: self.motions.ground.clone(),
            places: self.motions.places.clone(),
        });
        let repeat = motion.repeat.as_ref().filter(|_| motion.light.is_none());
        let painted = repeat.map(|repeat| {
            let to = self.posed(look, &repeat.pose);
            Painted::of(look, &to, repeat)
        });
        if let Some(Some(painted)) = &painted {
            element.style().opacity = Some(painted.peak());
        }
        let shifted = Shifted {
            child: Some(element),
            drawn: None,
            by: [0.; 2],
            turn: UNTURNED,
            slid: Point::default(),
            at: Point::default(),
            place,
            ends: None,
        };
        let motion_of = motion_key(&path, native_id);
        let id = ElementId::Integer(motion_of);
        if let Some(painted) = painted {
            return match painted {
                Some(painted) => shifted
                    .played(move |bounds, window| painted.motion(bounds, window.scale_factor()))
                    .into_any_element(),
                None => shifted.into_any_element(),
            };
        }
        let entering = motion.enter.as_ref().map(|leg| {
            let from = Pose {
                look: Arc::new(self.posed(look, &leg.pose)),
                by: leg.pose.translate.unwrap_or_default(),
                turn: turn_of(&leg.pose),
            };
            Play::new(from, leg.timing.clone())
        });
        let moved = match identified {
            true => self.motions.take_moved(&path),
            false => None,
        };
        let walk = self.motions.walk;
        let drawn_before = self.motions.drawn_before;
        let key = (path, native_id.clone());
        let seen = match self.motions.seen.remove(&key) {
            None => Seen {
                look: look.clone(),
                looks: Track::begins(entering.filter(|_| drawn_before)),
                places: Track::begins(None),
                last: walk,
                pressed,
            },
            Some(seen) => seen.next(look, motion, moved, walk, pressed),
        };
        let restart = seen.looks.generation;
        let element = match &seen.looks.play {
            Some(play) => Swing {
                from: play.from.clone(),
                to: look.clone(),
                by_from: play.by,
                by_to: [0.; 2],
                turn_from: play.turn,
                turn_to: UNTURNED,
            }
            .play(
                shifted,
                id,
                &play.timing,
                play.reached.clone(),
                None,
                restart,
            ),
            None => Swing {
                from: look.clone(),
                to: look.clone(),
                by_from: [0.; 2],
                by_to: [0.; 2],
                turn_from: UNTURNED,
                turn_to: UNTURNED,
            }
            .play(shifted, id, &STILL, Rc::default(), None, restart),
        };
        let element = match motion.layout {
            Some(_) => slides(element, motion_of, &seen.places),
            None => element.into_any_element(),
        };
        self.motions.seen.insert(key, seen);
        element
    }

    pub(super) fn ghosts(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(pane) = self.motions.pane.get() else {
            return Vec::new();
        };
        let mut ghosts = std::mem::take(&mut self.motions.ghosts);
        let mut drawn = Vec::new();
        for ghost in &mut ghosts {
            let mut path = ghost.path.clone();
            if wire::identity::segment(ghost.node.identity().cloned(), None).is_some() {
                path.pop();
            }
            let path = std::mem::replace(&mut self.authored_path, path);
            let index = std::mem::take(&mut self.render_index);
            std::mem::swap(&mut self.styles, &mut ghost.styles);
            let node = self.node(&ghost.node, window, cx);
            std::mem::swap(&mut self.styles, &mut ghost.styles);
            self.render_index = index;
            self.authored_path = path;
            let at = ghost.at.origin - pane;
            let frame = div()
                .absolute()
                .left(at.x)
                .top(at.y)
                .w(ghost.at.size.width)
                .h(ghost.at.size.height)
                .child(node);
            let shifted = Shifted {
                child: Some(frame),
                drawn: None,
                by: [0.; 2],
                turn: UNTURNED,
                slid: Point::default(),
                at: Point::default(),
                place: None,
                ends: None,
            };
            let swing = Swing {
                from: Arc::new(StyleRefinement::default()),
                to: Arc::new(ghost.pose.clone()),
                by_from: [0.; 2],
                by_to: ghost.by,
                turn_from: UNTURNED,
                turn_to: ghost.turn,
            };
            let ends = Some(ghost.done.clone());
            let id = ElementId::Integer(ghost.id);
            let leaving = swing.play(shifted, id, &ghost.timing, Rc::default(), ends, 0);
            drawn.push(leaving.into_any_element());
        }
        self.motions.ghosts = ghosts;
        drawn
    }

    pub(super) fn held_while_pressed<E: gpui_kit::InteractiveElement>(
        &self,
        element: E,
        native_id: &ElementId,
        cx: &mut Context<Self>,
    ) -> E {
        let key = motion_key(&self.authored_path, native_id);
        let left = gpui_kit::MouseButton::Left;
        element
            .on_mouse_down(
                left,
                cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                    this.motions.pressed = Some(key);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                left,
                cx.listener(move |this, _: &gpui_kit::MouseUpEvent, _, cx| this.released(key, cx)),
            )
            .on_mouse_up_out(
                left,
                cx.listener(move |this, _: &gpui_kit::MouseUpEvent, _, cx| this.released(key, cx)),
            )
    }

    fn released(&mut self, key: u64, cx: &mut Context<Self>) {
        if self.motions.pressed == Some(key) {
            self.motions.pressed = None;
            cx.notify();
        }
    }

    fn posed(&self, look: &StyleRefinement, pose: &wire::Pose) -> StyleRefinement {
        let mut posed = look.clone();
        if let Some(id) = pose.style {
            posed.refine(&super::interactivity::drawn(
                &self.styles,
                id,
                self.text_scale,
            ));
        }
        posed
    }
}

impl Painted {
    fn of(from: &StyleRefinement, to: &StyleRefinement, repeat: &wire::Leg) -> Option<Self> {
        let mut laid = to.clone();
        laid.opacity = from.opacity;
        laid.background = from.background.clone();
        laid.border_color = from.border_color;
        laid.text.color = from.text.color;
        let by_own = [
            of_own(&from.inset.left, &to.inset.left, &from.size.width)?,
            of_own(&from.inset.top, &to.inset.top, &from.size.height)?,
        ];
        laid.inset.left = from.inset.left;
        laid.inset.top = from.inset.top;
        if laid != *from {
            return None;
        }
        let solid = |fill: &Option<Fill>| match fill {
            Some(Fill::Color(background)) => background.as_solid(),
            None => None,
        };
        let own = [
            (solid(&from.background), solid(&to.background)),
            (from.border_color, to.border_color),
            (from.text.color, to.text.color),
        ];
        let changes = [
            from.background != to.background,
            from.border_color != to.border_color,
            from.text.color != to.text.color,
        ];
        let colors = own
            .into_iter()
            .zip(changes)
            .filter(|(_, changes)| *changes)
            .map(|((from, to), _)| Some((from.filter(|from| from.a > 0.)?, to?)))
            .collect::<Option<Vec<_>>>()?;
        let alike = |a: Hsla, b: Hsla| (a.h, a.s, a.l) == (b.h, b.s, b.l);
        let one_end = |(starts, ends): &(Hsla, Hsla)| {
            own.iter()
                .filter_map(|(from, to)| from.zip(*to))
                .all(|(from, to)| !alike(from, *starts) || (from, to) == (*starts, *ends))
        };
        if !colors.iter().all(one_end) {
            return None;
        }
        let opacity = [from.opacity.unwrap_or(1.), to.opacity.unwrap_or(1.)];
        opacity.iter().any(|opacity| *opacity > 0.).then(|| Self {
            opacity,
            colors,
            by: repeat.pose.translate.unwrap_or_default(),
            by_own,
            turn: turn_of(&repeat.pose),
            timing: repeat.timing.clone(),
            alternate: repeat.alternate,
        })
    }

    fn peak(&self) -> f32 {
        self.opacity[0].max(self.opacity[1])
    }

    fn motion(self, bounds: Bounds<Pixels>, scale_factor: f32) -> PaintMotion {
        let by = [
            self.by[0] + self.by_own[0] * f32::from(bounds.size.width),
            self.by[1] + self.by_own[1] * f32::from(bounds.size.height),
        ]
        .map(|by| by * scale_factor);
        let within = self.within(bounds.scale(scale_factor), by);
        let centre = bounds.center().scale(scale_factor);
        let (round, ease) = rounds(&self.timing, self.alternate);
        PaintMotion {
            round,
            delay: Duration::from_millis(u64::from(self.timing.delay_ms)),
            essential: false,
            within,
            pose: Rc::new(move |t| {
                let t = match self.alternate {
                    true => ease(1. - (2. * t - 1.).abs()),
                    false => ease(t),
                };
                let by = by.map(|by| by * t);
                let turn = [
                    mix(UNTURNED[0], self.turn[0], t),
                    mix(UNTURNED[1], self.turn[1], t),
                ];
                let colors = self.colors.iter().filter_map(|(from, to)| {
                    colour(&Some(*from), &Some(*to), t).map(|shown| (*from, shown))
                });
                PaintPose {
                    opacity: mix(self.opacity[0], self.opacity[1], t) / self.peak(),
                    colors: colors.collect(),
                    ..PaintPose::about(centre, by, turn[0], turn[1])
                }
            }),
        }
    }

    fn within(&self, at: Bounds<ScaledPixels>, by: [f32; 2]) -> Bounds<ScaledPixels> {
        let reach = reach(&self.timing.curve);
        let grown = reach
            .map(|t| mix(UNTURNED[0], self.turn[0], t).abs())
            .into_iter()
            .fold(1., f32::max);
        let size = match self.turn[1] == UNTURNED[1] {
            true => at.size.map(|side| ScaledPixels(side.0 * grown)),
            false => {
                let across = at.size.width.0.hypot(at.size.height.0) * grown;
                gpui_kit::size(ScaledPixels(across), ScaledPixels(across))
            }
        };
        let [first, last] = reach.map(|t| {
            let by = by.map(|by| ScaledPixels(by * t));
            Bounds::centered_at(at.center() + point(by[0], by[1]), size)
        });
        first.union(&last)
    }
}

impl Swing {
    fn play<E: IntoElement + Styled + 'static>(
        self,
        mut shifted: Shifted<E>,
        id: ElementId,
        timing: &wire::Timing,
        reached: Rc<Cell<f32>>,
        ends: Option<Rc<Cell<bool>>>,
        restart: u64,
    ) -> AnimationElement<Shifted<E>> {
        let legs = legs(timing);
        let last = legs.len() - 1;
        shifted.ends = ends.clone();
        shifted
            .with_animations(id, legs, move |mut shifted, leg, t| {
                let held = leg < last;
                let t = match held {
                    true => 0.,
                    false => t,
                };
                reached.set(t);
                if let Some(child) = shifted.child.as_mut() {
                    ease_into(child.style(), &self.from, &self.to, t);
                }
                shifted.by = [
                    mix(self.by_from[0], self.by_to[0], t),
                    mix(self.by_from[1], self.by_to[1], t),
                ];
                shifted.turn = [
                    mix(self.turn_from[0], self.turn_to[0], t),
                    mix(self.turn_from[1], self.turn_to[1], t),
                ];
                let ended = !held && t >= 1.;
                if let Some(ends) = ends.as_ref().filter(|_| ended) {
                    ends.set(true);
                }
                shifted
            })
            .restarting_on(restart)
    }
}

fn slides<E: IntoElement + Styled + 'static>(
    element: AnimationElement<Shifted<E>>,
    motion_of: u64,
    places: &Track<Slide>,
) -> AnyElement {
    let (from, timing) = match &places.play {
        Some(slide) => (slide.from, &slide.timing),
        None => (Point::default(), &STILL),
    };
    let legs = legs(timing);
    let last = legs.len() - 1;
    element
        .with_animations(
            ElementId::NamedInteger("slides".into(), motion_of),
            legs,
            move |element, leg, t| {
                let left = match leg < last {
                    true => 1.,
                    false => 1. - t,
                };
                element.map_element(|mut shifted| {
                    shifted.slid = from.map(|by| by * left);
                    shifted
                })
            },
        )
        .restarting_on(places.generation)
        .into_any_element()
}

fn legs(timing: &wire::Timing) -> Vec<Animation> {
    let ease = easing(&timing.curve);
    let length = Duration::from_millis(u64::from(timing.duration_ms.max(1)));
    let animation = Animation::new(length).with_easing(move |t| ease(t));
    let animation = match timing.curve.steps.filter(|steps| *steps > 0) {
        Some(steps) => animation.with_steps(steps),
        None => animation,
    };
    match timing.delay_ms {
        0 => vec![animation],
        delay => vec![
            Animation::new(Duration::from_millis(u64::from(delay))).with_steps(1),
            animation,
        ],
    }
}

impl<E: IntoElement + 'static> Shifted<E> {
    fn shift(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Point<Pixels> {
        let by = point(px(self.by[0]), px(self.by[1]));
        let slid = self.slid;
        if self.ends.as_ref().is_some_and(|ends| ends.get()) {
            window.request_animation_frame();
        }
        let Some(place) = &self.place else {
            return by + slid;
        };
        let laid = laid_box(bounds, window).origin;
        let ground = place.ground.get();
        let mut places = place.places.borrow_mut();
        let was = places.get(&place.path).copied();
        let moved = was
            .filter(|was| place.layout && was.ground == ground && was.laid != laid)
            .map(|was| was.laid - laid + slid);
        if moved.is_some() {
            window.request_animation_frame();
        }
        let held = was.and_then(|was| was.moved);
        places.insert(
            place.path.clone(),
            Placed {
                seen: bounds,
                laid,
                ground,
                moved: moved.or(held),
            },
        );
        by + moved.unwrap_or(slid)
    }
}

impl<E: IntoElement + 'static> IntoElement for Shifted<E> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<E: IntoElement + 'static> Element for Shifted<E> {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut drawn = (self.child.take())
            .expect("an element is laid out once")
            .into_any_element();
        let layout = drawn.request_layout(window, cx);
        self.drawn = Some(drawn);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let by = self.shift(bounds, window);
        self.at = by;
        if let Some(drawn) = self.drawn.as_mut() {
            window.with_element_offset(by, |window| drawn.prepaint(window, cx));
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(drawn) = self.drawn.as_mut() else {
            return;
        };
        if self.turn == UNTURNED {
            drawn.paint(window, cx);
            return;
        }
        let centre = (bounds.center() + self.at).scale(window.scale_factor());
        let transformation =
            PaintPose::about(centre, [0.; 2], self.turn[0], self.turn[1]).transformation;
        window.with_element_transform(transformation, |window| drawn.paint(window, cx));
    }
}

fn laid_box(bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    Bounds::new(bounds.origin - window.element_offset(), bounds.size)
}

fn turn_of(pose: &wire::Pose) -> [f32; 2] {
    [pose.scale.unwrap_or(1.), pose.rotate_turns.unwrap_or(0.)]
}

fn inert(node: &mut wire::Node) {
    if let Some(interactivity) = node.interactivity_mut() {
        *interactivity = Default::default();
    }
    node.children_mut().iter_mut().for_each(inert);
}

fn motion_key(path: &AuthoredPath, id: &ElementId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut key = std::hash::DefaultHasher::new();
    (path, id, "motion").hash(&mut key);
    key.finish()
}

pub(super) fn rounds(
    timing: &wire::Timing,
    alternate: bool,
) -> (MotionRound, Rc<dyn Fn(f32) -> f32>) {
    let lasts = Duration::from_millis(u64::from(timing.duration_ms.max(1)));
    let steps = timing.curve.steps.and_then(NonZeroU32::new);
    match steps.filter(|_| !alternate) {
        Some(steps) => (MotionRound::Even(lasts, steps), Rc::new(|t| t)),
        None => (MotionRound::Smooth(lasts), easing(&timing.curve)),
    }
}

fn easing(curve: &wire::Curve) -> Rc<dyn Fn(f32) -> f32> {
    if let Some(steps) = curve.steps.filter(|steps| *steps > 0) {
        let steps = steps as f32;
        return Rc::new(move |t| (t * steps).floor().min(steps) / steps);
    }
    if let Some(damping) = curve.spring_damping {
        return Rc::new(move |t| spring(damping, t));
    }
    if let Some(points) = curve.bezier {
        return Rc::new(move |t| bezier(points, t));
    }
    Rc::new(|t| t)
}

fn of_own(from: &Option<Length>, to: &Option<Length>, side: &Option<Length>) -> Option<f32> {
    let fraction = |length: &Option<Length>| match length {
        Some(Length::Definite(DefiniteLength::Fraction(share))) => Some(*share),
        _ => None,
    };
    if from == to {
        return Some(0.);
    }
    let side = fraction(side).filter(|side| *side > 0.)?;
    Some((fraction(to)? - fraction(from)?) / side)
}

fn reach(curve: &wire::Curve) -> [f32; 2] {
    match (curve.steps, curve.spring_damping, curve.bezier) {
        (Some(1..), _, _) | (_, None, None) => [0., 1.],
        (_, Some(_), _) => [0., 2.],
        (_, None, Some([_, y1, _, y2])) => [y1.min(y2).min(0.), y1.max(y2).max(1.)],
    }
}

fn spring(damping: f32, t: f32) -> f32 {
    if t >= 1. {
        return 1.;
    }
    let damping = damping.clamp(f32::EPSILON, 1.);
    let natural = SETTLED_DECAY / damping;
    let decay = (-damping * natural * t).exp();
    if damping >= 1. {
        return 1. - (1. + natural * t) * decay;
    }
    let damped = natural * (1. - damping * damping).sqrt();
    1. - decay * ((damped * t).cos() + damping * natural / damped * (damped * t).sin())
}

fn bezier([x1, y1, x2, y2]: [f32; 4], t: f32) -> f32 {
    let (x1, x2) = (x1.clamp(0., 1.), x2.clamp(0., 1.));
    let along = |a: f32, b: f32, u: f32| {
        3. * (1. - u) * (1. - u) * u * a + 3. * (1. - u) * u * u * b + u * u * u
    };
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..BISECTIONS {
        let middle = (low + high) / 2.;
        match along(x1, x2, middle) < t {
            true => low = middle,
            false => high = middle,
        }
    }
    along(y1, y2, (low + high) / 2.)
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

macro_rules! ease_fields {
    ($slot:expr, $from:expr, $to:expr, $t:expr, $mixed:expr, [$($field:ident),+]) => {
        $( eased(&mut $slot.$field, &$from.$field, &$to.$field, $t, $mixed); )+
    };
}

pub(super) fn ease_into(
    style: &mut StyleRefinement,
    from: &StyleRefinement,
    to: &StyleRefinement,
    t: f32,
) {
    let ends = match t >= 1. {
        true => to,
        false => from,
    };
    if from.display != to.display {
        style.display = ends.display;
    }
    if from.visibility != to.visibility {
        style.visibility = ends.visibility;
    }
    if from.box_shadow != to.box_shadow {
        style.box_shadow = ends.box_shadow.clone();
    }
    if from.opacity != to.opacity {
        let opacity = mix(from.opacity.unwrap_or(1.), to.opacity.unwrap_or(1.), t);
        style.opacity = Some(opacity);
    }
    eased(
        &mut style.background,
        &from.background,
        &to.background,
        t,
        fill,
    );
    eased(
        &mut style.border_color,
        &from.border_color,
        &to.border_color,
        t,
        colour,
    );
    eased(
        &mut style.text.color,
        &from.text.color,
        &to.text.color,
        t,
        colour,
    );
    eased(
        &mut style.text.font_size,
        &from.text.font_size,
        &to.text.font_size,
        t,
        absolute,
    );
    ease_fields!(
        style.padding,
        from.padding,
        to.padding,
        t,
        definite,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.margin,
        from.margin,
        to.margin,
        t,
        length,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.inset,
        from.inset,
        to.inset,
        t,
        length,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.border_widths,
        from.border_widths,
        to.border_widths,
        t,
        absolute,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.corner_radii,
        from.corner_radii,
        to.corner_radii,
        t,
        absolute,
        [top_left, top_right, bottom_right, bottom_left]
    );
    ease_fields!(style.size, from.size, to.size, t, length, [width, height]);
    ease_fields!(
        style.min_size,
        from.min_size,
        to.min_size,
        t,
        length,
        [width, height]
    );
    ease_fields!(
        style.max_size,
        from.max_size,
        to.max_size,
        t,
        length,
        [width, height]
    );
    ease_fields!(style.gap, from.gap, to.gap, t, definite, [width, height]);
}

fn eased<T: PartialEq>(
    slot: &mut Option<T>,
    from: &Option<T>,
    to: &Option<T>,
    t: f32,
    mixed: fn(&Option<T>, &Option<T>, f32) -> Option<T>,
) {
    if from != to {
        *slot = mixed(from, to, t);
    }
}

fn colour(from: &Option<Hsla>, to: &Option<Hsla>, t: f32) -> Option<Hsla> {
    if t >= 1. {
        return *to;
    }
    let clear = |colour: Hsla| Hsla { a: 0., ..colour };
    let (from, to) = match (from, to) {
        (Some(from), Some(to)) => (*from, *to),
        (None, Some(to)) => (clear(*to), *to),
        (Some(from), None) => (*from, clear(*from)),
        (None, None) => return None,
    };
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    Some(Hsla::from(Rgba {
        r: mix(from.r, to.r, t),
        g: mix(from.g, to.g, t),
        b: mix(from.b, to.b, t),
        a: mix(from.a, to.a, t),
    }))
}

fn fill(from: &Option<Fill>, to: &Option<Fill>, t: f32) -> Option<Fill> {
    if t >= 1. {
        return to.clone();
    }
    let solid = |fill: &Option<Fill>| match fill {
        Some(Fill::Color(background)) => background.as_solid().map(Some),
        None => Some(None),
    };
    match (solid(from), solid(to)) {
        (Some(from_solid), Some(to_solid)) => colour(&from_solid, &to_solid, t)
            .map(|mixed| Fill::Color(gpui_kit::solid_background(mixed))),
        _ => from.clone(),
    }
}

fn pixels(length: AbsoluteLength) -> Option<f32> {
    match length {
        AbsoluteLength::Pixels(pixels) => Some(f32::from(pixels)),
        AbsoluteLength::Rems(_) => None,
    }
}

fn absolute(
    from: &Option<AbsoluteLength>,
    to: &Option<AbsoluteLength>,
    t: f32,
) -> Option<AbsoluteLength> {
    if t >= 1. {
        return *to;
    }
    let none = AbsoluteLength::Pixels(px(0.));
    match (pixels(from.unwrap_or(none)), pixels(to.unwrap_or(none))) {
        (Some(a), Some(b)) => Some(AbsoluteLength::Pixels(px(mix(a, b, t)))),
        _ => *from,
    }
}

fn definite(
    from: &Option<DefiniteLength>,
    to: &Option<DefiniteLength>,
    t: f32,
) -> Option<DefiniteLength> {
    if t >= 1. {
        return *to;
    }
    let none = DefiniteLength::Absolute(AbsoluteLength::Pixels(px(0.)));
    match (from.unwrap_or(none), to.unwrap_or(none)) {
        (DefiniteLength::Absolute(a), DefiniteLength::Absolute(b)) => {
            absolute(&Some(a), &Some(b), t).map(DefiniteLength::Absolute)
        }
        (DefiniteLength::Fraction(a), DefiniteLength::Fraction(b)) => {
            Some(DefiniteLength::Fraction(mix(a, b, t)))
        }
        _ => *from,
    }
}

fn length(from: &Option<Length>, to: &Option<Length>, t: f32) -> Option<Length> {
    if t >= 1. {
        return *to;
    }
    match (from, to) {
        (Some(Length::Definite(a)), Some(Length::Definite(b))) => {
            definite(&Some(*a), &Some(*b), t).map(Length::Definite)
        }
        _ => *from,
    }
}

#[cfg(test)]
mod curve_tests {
    use super::*;

    #[test]
    fn every_curve_starts_at_rest_and_ends_arrived() {
        let curves = [
            wire::Curve::default(),
            wire::Curve {
                bezier: Some([0.05, 0.7, 0.1, 1.0]),
                ..Default::default()
            },
            wire::Curve {
                spring_damping: Some(0.6),
                ..Default::default()
            },
            wire::Curve {
                steps: Some(3),
                ..Default::default()
            },
        ];
        for curve in curves {
            let ease = easing(&curve);
            assert!(ease(0.).abs() < 1e-3, "{curve:?}");
            assert!((ease(1.) - 1.).abs() < 1e-3, "{curve:?}");
        }
    }

    #[test]
    fn a_colour_halfway_is_between_its_ends() {
        let red: Hsla = gpui_kit::rgb(0xff0000).into();
        let blue: Hsla = gpui_kit::rgb(0x0000ff).into();
        let half = Rgba::from(colour(&Some(red), &Some(blue), 0.5).unwrap());
        assert!((half.r - 0.5).abs() < 0.02, "{half:?}");
        assert!((half.b - 0.5).abs() < 0.02, "{half:?}");
    }
}
