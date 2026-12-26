//! A node that leaves as dust (`wire::Exit::dust`): its ghost is wiped away from its left edge,
//! and as the wipe passes, dots of its own ink rise off it and fade.
use super::accessibility::{Measured, PressedAt};
use super::moving::{easing, legs, solid};
use super::*;
use gpui_kit::{
    AnimationClock, AnimationExt as _, AnyElement, App, Bounds, ContentMask, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, Pixels, TextLayout, Window, canvas, point, px, size,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const DOTS: u64 = 520;
const OF_BOXES: f32 = 0.2;
const LEAVES_BY: f32 = 0.92;
const STRAYS: f32 = 0.145;
const LIVES: f32 = 0.9;
const LASTS: f32 = LEAVES_BY + STRAYS + LIVES;
const STRONGEST: f32 = 0.75;
const PAST_THE_INK: f32 = 6.;

pub(super) type Inks = Rc<RefCell<Vec<Ink>>>;
pub(super) type Clouded = Rc<RefCell<Option<Cloud>>>;

/// What dots are made of: the words a ghost draws, and the faces and boxes it paints.
pub(super) enum Ink {
    Words {
        layout: TextLayout,
        colour: Rc<Cell<Option<Hsla>>>,
    },
    Painted {
        at: PressedAt,
        colour: Option<Hsla>,
    },
}

pub(super) struct Dot {
    at: [f32; 2],
    leaves: f32,
    lift: f32,
    side: f32,
    radius: f32,
    sways: f32,
    colour: Hsla,
}

pub(super) struct Cloud {
    across: f32,
    dots: Vec<Dot>,
}

struct Dust {
    ghost: AnyElement,
    inks: Inks,
    cloud: Clouded,
    curve: wire::Curve,
    t: f32,
}

struct Rolls(u64);

impl Rolls {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn within(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.roll()
    }

    fn one_of(&mut self, count: usize) -> usize {
        ((self.roll() * count as f32) as usize).min(count.saturating_sub(1))
    }
}

struct Letter {
    left: f32,
    right: f32,
    top: f32,
    tall: f32,
    colour: Hsla,
}

struct Patch {
    at: Bounds<Pixels>,
    colour: Hsla,
}

fn letters(inks: &[Ink]) -> Vec<Letter> {
    let words = inks.iter().filter_map(|ink| match ink {
        Ink::Words { layout, colour } => Some((layout, colour.get()?)),
        Ink::Painted { .. } => None,
    });
    words
        .flat_map(|(layout, colour)| {
            let tall = f32::from(layout.line_height());
            let text = layout.text();
            let drawn: Vec<Letter> = text
                .char_indices()
                .filter(|(_, letter)| !letter.is_whitespace())
                .filter(|(at, _)| layout.inline_element_at(*at).is_none())
                .filter_map(|(at, letter)| {
                    let from = layout.position_for_index(at)?;
                    let to = layout.position_for_index(at + letter.len_utf8());
                    let left = f32::from(from.x);
                    let right = to
                        .filter(|to| to.y == from.y && to.x > from.x)
                        .map_or(left + tall / 2., |to| f32::from(to.x));
                    Some(Letter {
                        left,
                        right,
                        top: f32::from(from.y),
                        tall,
                        colour,
                    })
                })
                .collect();
            drawn
        })
        .collect()
}

fn patches(inks: &[Ink], otherwise: Option<Hsla>, window: &Window) -> Vec<Patch> {
    let painted = inks.iter().filter_map(|ink| match ink {
        Ink::Painted { at, colour } => Some(Patch {
            at: at.get()?.now(window),
            colour: colour.or(otherwise)?,
        }),
        Ink::Words { .. } => None,
    });
    painted.filter(|patch| !patch.at.is_empty()).collect()
}

impl Cloud {
    fn over(bounds: Bounds<Pixels>, letters: &[Letter], patches: &[Patch]) -> Self {
        let origin = [f32::from(bounds.origin.x), f32::from(bounds.origin.y)];
        let ink_ends = (letters.iter().map(|letter| letter.right))
            .chain(patches.iter().map(|patch| f32::from(patch.at.right())))
            .fold(origin[0], f32::max);
        let across = (ink_ends - origin[0] + PAST_THE_INK).min(f32::from(bounds.size.width));
        let of_boxes = match (letters.is_empty(), patches.is_empty()) {
            (_, true) => 0.,
            (true, false) => 1.,
            (false, false) => OF_BOXES,
        };
        let mut rolls = Rolls(DOTS);
        let count = match letters.is_empty() && patches.is_empty() {
            true => 0,
            false => DOTS,
        };
        let dots = (0..count).map(|_| {
            let (x, y, colour) = match rolls.roll() < of_boxes {
                true => {
                    let patch = &patches[rolls.one_of(patches.len())];
                    let turn = rolls.within(0., std::f32::consts::TAU);
                    let out = rolls.roll().sqrt() / 2.;
                    let centre = patch.at.center();
                    let x = f32::from(centre.x) + f32::from(patch.at.size.width) * out * turn.cos();
                    let y =
                        f32::from(centre.y) + f32::from(patch.at.size.height) * out * turn.sin();
                    (x, y, patch.colour)
                }
                false => {
                    let letter = &letters[rolls.one_of(letters.len())];
                    let x = rolls.within(letter.left, letter.right);
                    let y = letter.top + letter.tall * rolls.within(0.2, 0.8);
                    (x, y, letter.colour)
                }
            };
            let at = [x - origin[0], y - origin[1]];
            Dot {
                at,
                leaves: (at[0] / across.max(1.)).clamp(0., 1.) * LEAVES_BY
                    + rolls.within(0., STRAYS),
                lift: rolls.within(18., 74.),
                side: rolls.within(6., 60.),
                radius: rolls.within(0.7, 1.7),
                sways: rolls.within(0., std::f32::consts::TAU),
                colour,
            }
        });
        Self {
            across,
            dots: dots.collect(),
        }
    }
}

impl Dot {
    fn at(&self, gone: f32) -> Option<([f32; 2], f32, Hsla)> {
        let lived = (gone - self.leaves) / LIVES;
        let is_out = lived > 0. && lived < 1.;
        if !is_out {
            return None;
        }
        let out = 1. - (1. - lived) * (1. - lived);
        let x = self.at[0] + self.side * out + 5. * (6. * lived + self.sways).sin();
        let y = self.at[1] - self.lift * out * lived - 4. * out;
        let colour = self.colour.opacity(STRONGEST * (1. - lived));
        Some(([x, y], self.radius * (1. - lived / 2.), colour))
    }
}

pub(super) fn leaves(
    ghost: AnyElement,
    inks: Inks,
    cloud: Clouded,
    timing: &wire::Timing,
    number: u64,
    gone: Rc<Cell<bool>>,
    clock: &AnimationClock,
) -> AnyElement {
    let whole = wire::Timing {
        duration_ms: (timing.duration_ms as f32 * LASTS) as u32,
        delay_ms: timing.delay_ms,
        curve: Default::default(),
    };
    let legs = legs(&whole, true);
    let last = legs.len() - 1;
    let dust = Dust {
        ghost,
        inks,
        cloud,
        curve: timing.curve.clone(),
        t: 0.,
    };
    dust.with_animations(ElementId::Integer(number), legs, move |mut dust, leg, t| {
        dust.t = match leg < last {
            true => 0.,
            false => t,
        };
        gone.set(dust.t >= 1.);
        dust
    })
    .on_clock(clock)
    .into_any_element()
}

impl Element for Dust {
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
        (self.ghost.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.t >= 1. {
            window.request_animation_frame();
        }
        self.ghost.prepaint(window, cx);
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
        let gone = self.t * LASTS;
        let wiped = easing(&self.curve)(gone.min(1.));
        let across = (self.cloud.borrow().as_ref()).map_or(px(0.), |cloud| px(cloud.across));
        if wiped < 1. {
            let mut left = bounds;
            left.origin.x += across * wiped;
            left.size.width -= across * wiped;
            let mask = Some(ContentMask { bounds: left });
            window.with_content_mask(mask, |window| self.ghost.paint(window, cx));
        }
        let mut cloud = self.cloud.borrow_mut();
        let cloud = cloud.get_or_insert_with(|| {
            let inks = self.inks.borrow();
            let letters = letters(&inks);
            let words = letters.first().map(|letter| letter.colour);
            Cloud::over(bounds, &letters, &patches(&inks, words, window))
        });
        for ([x, y], radius, colour) in cloud.dots.iter().filter_map(|dot| dot.at(gone)) {
            let centre = bounds.origin + point(px(x), px(y));
            let round = Bounds::centered_at(centre, size(px(radius * 2.), px(radius * 2.)));
            window.paint_quad(gpui_kit::fill(round, colour).corner_radii(px(radius)));
        }
    }
}

impl ViewTree {
    pub(super) fn inks_words(&self, layout: &TextLayout) -> Option<AnyElement> {
        let inks = self.motions.inks.as_ref()?;
        let colour = Rc::new(Cell::new(None));
        inks.borrow_mut().push(Ink::Words {
            layout: layout.clone(),
            colour: colour.clone(),
        });
        let reads = canvas(
            |_, _, _| (),
            move |_, (), window, _| colour.set(Some(window.text_style().color)),
        );
        Some(reads.absolute().size_0().into_any_element())
    }

    pub(super) fn inks_box(&self, node: &wire::Node, element: AnyElement) -> AnyElement {
        let Some(inks) = self.motions.inks.as_ref() else {
            return element;
        };
        let filled = (node.style()).and_then(|style| {
            solid(&self.styles.share(style).background).filter(|colour| colour.a > 0.)
        });
        let is_painted = filled.is_some() || matches!(node, wire::Node::Image { .. });
        if !is_painted {
            return element;
        }
        let at = PressedAt::default();
        inks.borrow_mut().push(Ink::Painted {
            at: at.clone(),
            colour: filled,
        });
        Measured { element, at }.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::prelude::*;
    use gpui_kit::{StyledText, TestAppContext, div};

    use super::*;

    #[test]
    fn a_dot_leaves_as_the_wipe_passes_it_and_is_gone_at_the_end() {
        let dot = Dot {
            at: [50., 10.],
            leaves: 0.4,
            lift: 40.,
            side: 20.,
            radius: 1.,
            sways: 0.,
            colour: gpui_kit::black(),
        };
        assert!(dot.at(0.4).is_none(), "not before the wipe");
        let (early, _, strong) = dot.at(0.5).unwrap();
        let (late, _, weak) = dot.at(1.2).unwrap();
        assert!(late[1] < early[1], "it rises");
        assert!(weak.a < strong.a, "it fades");
        assert!(dot.at(LASTS).is_none());
    }

    #[test]
    fn a_ghost_with_no_ink_leaves_no_dots() {
        let bounds = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(100.), px(20.)),
        };
        assert!(Cloud::over(bounds, &[], &[]).dots.is_empty());
    }

    #[gpui_kit::test]
    fn words_an_element_is_drawn_over_leave_no_dots(cx: &mut TestAppContext) {
        let text = StyledText::new("to @ada now");
        let layout = text.layout().clone();
        let cx = cx.add_empty_window();
        cx.draw(point(px(0.), px(0.)), size(px(500.), px(100.)), |_, _| {
            let drawn = div().w(px(40.)).h(px(10.)).into_any_element();
            div().child(text.with_elements([(3..7, drawn)]))
        });
        let colour = Rc::new(Cell::new(Some(gpui_kit::black())));
        let letters = letters(&[Ink::Words { layout, colour }]);
        assert_eq!(letters.len(), "tonow".len());
    }

    #[test]
    fn rolls_stay_within_their_ends() {
        let mut rolls = Rolls(3);
        assert!((0..1000).all(|_| (2.0..5.0).contains(&rolls.within(2., 5.))));
    }
}
