//! The light a node's motion has go over the words it holds (`wire::Light`, view-wire's README,
//! Movement): the words are painted once, in upright slices, and the scene plays each slice from
//! the words' rest to whole and back as the light passes it, with nothing rendered or laid out.
use super::*;
use crate::render::moving::rounds;
use gpui_kit::{ContentMask, PaintMotion, PaintPose, TransformationMatrix};
use std::rc::Rc;
use std::time::Duration;

#[cfg(test)]
mod tests;

const SLICE: f32 = 3.;
const FALLOFF: f32 = 6.5;
const WITHIN_A_PIXEL: f32 = 0.25;

#[derive(Clone)]
pub(in crate::render) struct Lighting {
    light: wire::Light,
    timing: wire::Timing,
}

impl Lighting {
    pub(in crate::render) fn of(repeat: &wire::Repeat) -> Option<Self> {
        Some(Self {
            light: repeat.light.clone()?,
            timing: repeat.timing.clone(),
        })
    }
}

pub(super) struct Lit {
    words: AnyElement,
    layout: TextLayout,
    lighting: Lighting,
}

pub(super) fn lit(words: StyledText, light: Option<Lighting>) -> AnyElement {
    let layout = words.layout().clone();
    let words = words.into_any_element();
    match light {
        Some(lighting) => Lit {
            words,
            layout,
            lighting,
        }
        .into_any_element(),
        None => words,
    }
}

fn brightness(light: &wire::Light, from_middle: f32) -> f32 {
    let away = from_middle.abs() / light.reach.max(f32::EPSILON);
    let lit = match away < 1. {
        true => (-FALLOFF * away * away).exp(),
        false => 0.,
    };
    light.rest + (1. - light.rest) * lit
}

fn slices(
    over: Bounds<Pixels>,
    shown: Bounds<Pixels>,
    spill: f32,
    scale: f32,
) -> Vec<(Bounds<Pixels>, f32)> {
    if !over.intersects(&shown) {
        return Vec::new();
    }
    let first = (f32::from(over.left()) * scale).floor();
    let last = (f32::from(over.right()) * scale).ceil();
    let wide = (SLICE * scale).round().max(1.);
    let count = ((last - first) / wide).ceil();
    let shows = |edge: Pixels| (f32::from(edge) * scale - first) / wide;
    let seen_from = shows(shown.left()).floor().clamp(0., count) as usize;
    let seen_to = shows(shown.right()).ceil().clamp(0., count) as usize;
    let count = count as usize;
    let slice = |index: usize| {
        let left = first + wide * index as f32;
        let right = left + wide;
        let middle = (left + wide / 2.) / scale - f32::from(over.left());
        let left = match index {
            0 => left / scale - spill,
            _ => (left + WITHIN_A_PIXEL) / scale,
        };
        let right = match index + 1 == count {
            true => right / scale + spill,
            false => (right - WITHIN_A_PIXEL) / scale,
        };
        let from = point(px(left), over.top() - px(spill));
        let to = point(px(right), over.bottom() + px(spill));
        (Bounds::from_corners(from, to), middle)
    };
    (seen_from..seen_to).map(slice).collect()
}

impl Lit {
    fn over(&self, window: &Window) -> Option<Bounds<Pixels>> {
        let align = window.text_style().text_align;
        let geometry = gpui_base::text::TextRangeGeometry::new(&self.layout, align);
        let lines = geometry.bounds(0..usize::MAX);
        lines.reduce(|over, line| over.union(&line))
    }

    fn plays(&self, slice: Bounds<Pixels>, middle: f32, long: f32, scale: f32) -> PaintMotion {
        let Lighting { light, timing } = self.lighting.clone();
        let (round, ease) = rounds(&timing, false);
        PaintMotion {
            round,
            delay: Duration::from_millis(u64::from(timing.delay_ms)),
            essential: false,
            within: slice.scale(scale),
            pose: Rc::new(move |t| {
                let at = (long + 2. * light.reach) * ease(t) - light.reach;
                PaintPose {
                    transformation: TransformationMatrix::unit(),
                    opacity: brightness(&light, middle - at),
                    colors: Default::default(),
                    tile: None,
                }
            }),
        }
    }
}

impl Element for Lit {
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
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.words.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.words.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let still = cx.reduce_motion();
        let Some(over) = self.over(window).filter(|_| !still) else {
            self.words.paint(window, cx);
            return;
        };
        let scale = window.scale_factor();
        let long = f32::from(over.size.width);
        let spill = f32::from(self.layout.line_height());
        let slices = slices(over, window.content_mask().bounds, spill, scale);
        window.paint_layer(|window| {
            for (slice, middle) in slices {
                let plays = self.plays(slice, middle, long, scale);
                window.with_motion(plays, cx, |window, cx| {
                    let mask = ContentMask { bounds: slice };
                    window.with_content_mask(Some(mask), |window| {
                        (self.layout.paint_foreground(window, cx))
                            .expect("words are laid out before they are painted")
                    })
                });
            }
        });
    }
}
