//! The light a node's motion has go over the words it holds (`wire::Light`, view-wire's README,
//! Movement): a part over the words paints them in upright slices, each the nearer to whole the
//! nearer the light is, and is drawn again as the light goes, with nothing laid out.
use super::*;
use crate::render::moving::along;
use gpui_kit::{ContentMask, canvas, part};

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

impl Lighting {
    fn paints(
        &self,
        words: &TextLayout,
        over: Bounds<Pixels>,
        moved: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (t, moves) = along(&self.timing, false, window);
        window.moves(over, moves);
        let long = f32::from(over.size.width);
        let middle_at = (long + 2. * self.light.reach) * t - self.light.reach;
        let spill = f32::from(words.line_height());
        let shown = window.content_mask().bounds;
        let slices = slices(over, shown, spill, window.scale_factor());
        window.paint_layer(|window| {
            for (slice, middle) in slices {
                let shows = brightness(&self.light, middle - middle_at);
                window.with_element_opacity(Some(shows), |window| {
                    let mask = ContentMask { bounds: slice };
                    window.with_content_mask(Some(mask), |window| {
                        (words.paint_foreground_shifted(moved, window, cx))
                            .expect("words are laid out before they are painted")
                    })
                });
            }
        });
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
        if align != gpui_kit::TextAlign::Left {
            window.shows(gpui_kit::Shows::Box);
        }
        let geometry = gpui_base::text::TextRangeGeometry::new(&self.layout, align);
        let lines = geometry.bounds(0..usize::MAX);
        lines.reduce(|over, line| over.union(&line))
    }
}

impl Element for Lit {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Place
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
    ) -> Option<AnyElement> {
        self.words.prepaint(window, cx);
        let over = self.over(window).filter(|_| !cx.reduce_motion())?;
        let (words, lighting) = (self.layout.clone(), self.lighting.clone());
        let laid_at = window.pixel_snap_point(over.origin);
        let mut lit = part(move |_, _| {
            let (words, lighting) = (words.clone(), lighting.clone());
            let paint = move |over: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
                lighting.paints(&words, over, over.origin - laid_at, window, cx)
            };
            canvas(|_, _, _| (), paint).moving_along().size_full()
        })
        .into_any_element();
        lit.prepaint_as_root(over.origin, over.size.into(), window, cx);
        Some(lit)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        lit: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        match lit {
            Some(lit) => lit.paint(window, cx),
            None => self.words.paint(window, cx),
        }
    }
}
