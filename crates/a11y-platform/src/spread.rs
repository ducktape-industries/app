//! One look spreading over another from the press that chose it. While a look's control is on
//! screen its window keeps the scene it last showed; once the look has changed, each frame shows
//! the new scene within a circle that grows over the one kept, and no view is drawn for it.
use crate::WindowA11y;
use gpui::{
    Bounds, Corners, Edges, Pixels, Point, Primitive, PrimitiveBatch, Quad, ScaledPixels, Scene,
    Size, TransformationMatrix, point,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const BAND: f32 = 2.;

/// How far the circle has grown: 0 at the press, 1 once it has passed the window's far corner.
pub type Grown = Rc<dyn Fn() -> f32>;

#[derive(Default)]
pub(crate) struct Spreads {
    pub(crate) pressed: Cell<Point<Pixels>>,
    keeping: Cell<usize>,
    shown: RefCell<Option<Scene>>,
    under_way: RefCell<Option<UnderWay>>,
}

struct UnderWay {
    under: Scene,
    from: Point<Pixels>,
    grown: Grown,
}

/// Held while a look's control is on screen: its window keeps what it last showed.
pub struct Keeping(Rc<WindowA11y>);

impl Keeping {
    pub fn of(window: Rc<WindowA11y>) -> Self {
        let keeping = &window.spreads.keeping;
        keeping.set(keeping.get() + 1);
        Self(window)
    }
}

impl Drop for Keeping {
    fn drop(&mut self) {
        let spreads = &self.0.spreads;
        spreads.keeping.set(spreads.keeping.get() - 1);
        if spreads.keeping.get() == 0 {
            spreads.shown.replace(None);
        }
    }
}

impl Spreads {
    pub(crate) fn begin(&self, grown: Grown) {
        if let Some(under) = self.shown.borrow().as_ref().map(copy) {
            self.under_way.replace(Some(UnderWay {
                under,
                from: self.pressed.get(),
                grown,
            }));
        }
    }

    pub(crate) fn under_way(&self) -> bool {
        self.under_way.borrow().is_some()
    }

    pub(crate) fn needs_whole(&self) -> bool {
        self.keeping.get() > 0 || self.under_way()
    }

    pub(crate) fn over(&self, scene: &Scene, size: Size<Pixels>, scale: f32) -> Option<Scene> {
        let mut under_way = self.under_way.borrow_mut();
        let both = under_way
            .as_ref()
            .map(|spread| (spread, (spread.grown)()))
            .filter(|(_, grown)| *grown < 1.)
            .map(|(spread, grown)| {
                let circle = Circle::over(size, spread.from, grown, scale);
                circle.cut(&spread.under, scene)
            });
        if both.is_none() {
            *under_way = None;
        }
        if self.keeping.get() > 0 {
            let shown = copy(both.as_ref().unwrap_or(scene));
            self.shown.replace(Some(shown));
        }
        both
    }
}

fn copy(scene: &Scene) -> Scene {
    let mut copy = Scene::default();
    copy.shadows.clone_from(&scene.shadows);
    copy.quads.clone_from(&scene.quads);
    copy.paths.clone_from(&scene.paths);
    copy.underlines.clone_from(&scene.underlines);
    copy.monochrome_sprites
        .clone_from(&scene.monochrome_sprites);
    copy.subpixel_sprites.clone_from(&scene.subpixel_sprites);
    copy.polychrome_sprites
        .clone_from(&scene.polychrome_sprites);
    copy.surfaces.clone_from(&scene.surfaces);
    copy.native_views.clone_from(&scene.native_views);
    copy
}

fn as_drawn(scene: &Scene) -> impl Iterator<Item = Primitive> {
    fn each<T: Clone + Into<Primitive>>(held: &[T]) -> Vec<Primitive> {
        held.iter().cloned().map(Into::into).collect()
    }
    scene.batches().flat_map(move |batch| match batch {
        PrimitiveBatch::Shadows(range) => each(&scene.shadows[range]),
        PrimitiveBatch::Quads(range) => each(&scene.quads[range]),
        PrimitiveBatch::Paths(range) => each(&scene.paths[range]),
        PrimitiveBatch::Underlines(range) => each(&scene.underlines[range]),
        PrimitiveBatch::MonochromeSprites { range, .. } => each(&scene.monochrome_sprites[range]),
        PrimitiveBatch::SubpixelSprites { range, .. } => each(&scene.subpixel_sprites[range]),
        PrimitiveBatch::PolychromeSprites { range, .. } => each(&scene.polychrome_sprites[range]),
        PrimitiveBatch::Surfaces(range) => each(&scene.surfaces[range]),
        PrimitiveBatch::NativeViews(range) => each(&scene.native_views[range]),
    })
}

fn shown_through(whole: &Primitive, clip: Bounds<ScaledPixels>) -> Primitive {
    let mut part = whole.clone();
    let mask = match &mut part {
        Primitive::Shadow(shadow) => &mut shadow.content_mask,
        Primitive::Quad(quad) => &mut quad.content_mask,
        Primitive::Underline(underline) => &mut underline.content_mask,
        Primitive::MonochromeSprite(sprite) => &mut sprite.content_mask,
        Primitive::SubpixelSprite(sprite) => &mut sprite.content_mask,
        Primitive::PolychromeSprite(sprite) => &mut sprite.content_mask,
        Primitive::Surface(surface) => &mut surface.content_mask,
        Primitive::NativeView(view) => &mut view.content_mask,
        Primitive::Path(_) => return part,
    };
    mask.bounds = clip;
    part
}

#[derive(Clone, Copy, Debug)]
struct Circle {
    x: f32,
    y: f32,
    radius: f32,
}

impl Circle {
    fn over(size: Size<Pixels>, from: Point<Pixels>, grown: f32, scale: f32) -> Self {
        let (x, y) = (f32::from(from.x) * scale, f32::from(from.y) * scale);
        let (width, height) = (
            f32::from(size.width) * scale,
            f32::from(size.height) * scale,
        );
        let far = x.max(width - x).hypot(y.max(height - y));
        Self {
            x,
            y,
            radius: far * grown.max(0.),
        }
    }

    fn holds(&self, within: Bounds<ScaledPixels>) -> bool {
        let [left, top, right, bottom] = sides(within);
        let far = (self.x - left)
            .abs()
            .max((self.x - right).abs())
            .hypot((self.y - top).abs().max((self.y - bottom).abs()));
        far <= self.radius
    }

    fn clips(&self, within: Bounds<ScaledPixels>) -> Vec<Bounds<ScaledPixels>> {
        let mut clips = Vec::new();
        if within.is_empty() {
            return clips;
        }
        if self.holds(within) {
            clips.push(within);
            return clips;
        }
        let [left, top, right, bottom] = sides(within);
        let end = bottom.min(self.y + self.radius);
        let mut from = top.max((self.y - self.radius).floor());
        let mut whole: Option<f32> = None;
        while from < end {
            let to = (((from / BAND).floor() + 1.) * BAND).min(bottom);
            let away = (from + to) / 2. - self.y;
            let half = (self.radius * self.radius - away * away).max(0.).sqrt();
            let (starts, ends) = (left.max(self.x - half), right.min(self.x + half));
            let full = starts <= left && ends >= right;
            let ends_here = whole.take_if(|_| !full);
            if let Some(top) = ends_here {
                clips.push(boxed(left, top, right, from));
            }
            match full {
                true => _ = whole.get_or_insert(from),
                false if starts < ends => clips.push(boxed(starts, from, ends, to)),
                false => {}
            }
            from = to;
        }
        clips.extend(whole.map(|top| boxed(left, top, right, from)));
        clips
    }

    fn cut(&self, under: &Scene, over: &Scene) -> Scene {
        let mut both = Scene::default();
        let stays = |primitive: &Primitive| !matches!(primitive, Primitive::NativeView(_));
        for primitive in as_drawn(under).filter(stays) {
            both.insert_primitive(primitive);
        }
        for primitive in as_drawn(over) {
            let within = primitive
                .painted_bounds()
                .intersect(&primitive.content_mask().bounds);
            match self.round(&primitive, within) {
                Some(round) => both.insert_primitive(round),
                None => {
                    for clip in self.shows(&primitive, within) {
                        both.insert_primitive(shown_through(&primitive, clip));
                    }
                }
            }
        }
        both.finish();
        both
    }

    fn shows(&self, whole: &Primitive, within: Bounds<ScaledPixels>) -> Vec<Bounds<ScaledPixels>> {
        match whole {
            Primitive::NativeView(_) => vec![within],
            Primitive::Path(_) | Primitive::Surface(_) if self.covers(within) => vec![within],
            Primitive::Path(_) | Primitive::Surface(_) => Vec::new(),
            _ => self.clips(within),
        }
    }

    fn reaches(&self, within: Bounds<ScaledPixels>) -> bool {
        let [left, top, right, bottom] = sides(within);
        let across = self.x - self.x.min(right).max(left);
        let down = self.y - self.y.min(bottom).max(top);
        !within.is_empty() && across.hypot(down) < self.radius
    }

    fn covers(&self, within: Bounds<ScaledPixels>) -> bool {
        let middle = within.center();
        (middle.x.as_f32() - self.x).hypot(middle.y.as_f32() - self.y) <= self.radius
    }

    fn round(&self, primitive: &Primitive, within: Bounds<ScaledPixels>) -> Option<Quad> {
        let Primitive::Quad(quad) = primitive else {
            return None;
        };
        let plain = quad.background.as_solid().is_some()
            && quad.corner_radii == Corners::default()
            && quad.border_widths == Edges::default()
            && quad.transformation == TransformationMatrix::unit();
        let is_cut = plain && self.reaches(within) && !self.holds(within);
        if !is_cut {
            return None;
        }
        let mut round = *quad;
        round.bounds = boxed(
            self.x - self.radius,
            self.y - self.radius,
            self.x + self.radius,
            self.y + self.radius,
        );
        round.corner_radii = Corners::all(ScaledPixels(self.radius));
        round.content_mask.bounds = within;
        Some(round)
    }
}

fn sides(within: Bounds<ScaledPixels>) -> [f32; 4] {
    [
        within.left().as_f32(),
        within.top().as_f32(),
        within.right().as_f32(),
        within.bottom().as_f32(),
    ]
}

fn boxed(left: f32, top: f32, right: f32, bottom: f32) -> Bounds<ScaledPixels> {
    Bounds::from_corners(
        point(ScaledPixels(left), ScaledPixels(top)),
        point(ScaledPixels(right), ScaledPixels(bottom)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ContentMask, Hsla, PaintedPath, PathBuilder, px, size, solid_background};

    const CIRCLE: Circle = Circle {
        x: 100.,
        y: 100.,
        radius: 50.,
    };

    fn quad(sides: [f32; 4], colour: Hsla) -> Quad {
        let [left, top, right, bottom] = sides;
        let mut quad = Quad {
            bounds: boxed(left, top, right, bottom),
            background: solid_background(colour),
            ..Quad::default()
        };
        quad.content_mask.bounds = boxed(0., 0., 400., 400.);
        quad.transformation = TransformationMatrix::unit();
        quad
    }

    fn scene(quads: &[Quad]) -> Scene {
        let mut scene = Scene::default();
        for quad in quads {
            scene.insert_primitive(*quad);
        }
        scene.finish();
        scene
    }

    fn of(scene: &Scene, colour: Hsla) -> Vec<Quad> {
        let shows = |quad: &&Quad| quad.background.as_solid() == Some(colour);
        scene.quads.iter().filter(shows).copied().collect()
    }

    #[test]
    fn the_new_look_shows_inside_the_circle_and_the_old_outside_it() {
        let (was, now) = (gpui::red(), gpui::blue());
        let looks = |colour| {
            let inside = quad([90., 90., 110., 110.], colour);
            let outside = quad([200., 200., 220., 220.], colour);
            scene(&[inside, outside])
        };
        let both = CIRCLE.cut(&looks(was), &looks(now));
        assert_eq!(of(&both, was).len(), 2);
        let shown = of(&both, now);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].bounds, boxed(90., 90., 110., 110.));
        let last = both
            .quads
            .last()
            .and_then(|quad| quad.background.as_solid());
        assert_eq!(last, Some(now), "the new look is on top");
    }

    #[test]
    fn a_plain_ground_shows_as_the_circle_itself() {
        let ground = quad([0., 0., 400., 400.], gpui::blue());
        let both = CIRCLE.cut(&scene(&[]), &scene(&[ground]));
        let [round] = &both.quads[..] else {
            panic!("one circle, not {}", both.quads.len());
        };
        assert_eq!(round.bounds, boxed(50., 50., 150., 150.));
        assert_eq!(round.corner_radii, Corners::all(ScaledPixels(50.)));
        assert_eq!(round.content_mask.bounds, ground.bounds);
    }

    #[test]
    fn what_the_edge_crosses_shows_its_part_within_the_circle() {
        let mut card = quad([100., 60., 300., 140.], gpui::blue());
        card.corner_radii = Corners::all(ScaledPixels(8.));
        let both = CIRCLE.cut(&scene(&[]), &scene(&[card]));
        let mut area = 0.;
        let mut reached = 60.;
        for part in &both.quads {
            let [left, top, right, bottom] = sides(part.content_mask.bounds);
            assert_eq!(top, reached, "no row is left out or drawn twice");
            reached = bottom;
            assert_eq!(left, 100.);
            for y in [top, bottom] {
                let away = (right - 100.).hypot(y - 100.);
                assert!(away <= CIRCLE.radius + 1., "{away}");
            }
            area += (right - left) * (bottom - top);
            assert_eq!(part.bounds, card.bounds, "it stands where it stood");
        }
        assert_eq!(reached, 140.);
        assert!((3500. ..3540.).contains(&area), "{area}");
    }

    #[test]
    fn a_path_shows_whole_once_the_circle_is_over_its_middle() {
        let path = |left: f32, colour: Hsla| {
            let mut corners = PathBuilder::fill();
            let sides = [(left, 90.), (left + 20., 90.), (left, 110.)];
            corners.add_polygon(&sides.map(|(x, y)| point(px(x), px(y))), true);
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(400.)));
            let mask = ContentMask { bounds };
            PaintedPath::new(corners.build().unwrap(), 1., mask, colour.into())
        };
        let look = |colour| {
            let mut scene = Scene::default();
            scene.insert_primitive(quad([80., 80., 120., 120.], colour));
            scene.insert_primitive(path(90., colour));
            scene.insert_primitive(path(200., colour));
            scene.finish();
            scene
        };
        let both = CIRCLE.cut(&look(gpui::red()), &look(gpui::blue()));
        assert_eq!(both.paths.len(), 3, "the far one is still the old look's");
        let is_path = |primitive| matches!(primitive, Primitive::Path(_));
        let mut drawn = as_drawn(&both).map(is_path).collect::<Vec<_>>();
        assert_eq!(drawn.pop(), Some(true), "the new path is over the new quad");
        assert_eq!(
            drawn.pop(),
            Some(false),
            "the new quad is over the old paths"
        );
    }

    #[test]
    fn a_window_that_keeps_nothing_shows_a_new_look_at_once() {
        let window = Rc::new(WindowA11y::default());
        let looks = |colour| scene(&[quad([0., 0., 400., 400.], colour)]);
        let whole = size(px(400.), px(400.));
        assert!(
            window
                .spreads
                .over(&looks(gpui::red()), whole, 1.)
                .is_none()
        );
        window.spreads.begin(Rc::new(|| 0.5));
        assert!(!window.spreads.under_way());
    }

    #[test]
    fn a_look_spreads_until_it_has_passed_the_far_corner() {
        let window = Rc::new(WindowA11y::default());
        let keeping = Keeping::of(window.clone());
        let looks = |colour| scene(&[quad([0., 0., 400., 400.], colour)]);
        let whole = size(px(400.), px(400.));
        window.spreads.over(&looks(gpui::red()), whole, 1.);
        window.spreads.pressed.set(point(px(100.), px(100.)));
        let grown = Rc::new(Cell::new(0.5));
        let grows = grown.clone();
        window.spreads.begin(Rc::new(move || grows.get()));
        let both = window.spreads.over(&looks(gpui::blue()), whole, 1.);
        let round = of(&both.expect("both looks"), gpui::blue());
        let radius = round[0].corner_radii.top_left.as_f32();
        assert!((radius - 300f32.hypot(300.) / 2.).abs() < 0.01, "{radius}");
        assert!(window.spreads.under_way());
        grown.set(1.);
        assert!(
            window
                .spreads
                .over(&looks(gpui::blue()), whole, 1.)
                .is_none()
        );
        assert!(!window.spreads.under_way());
        drop(keeping);
        assert!(window.spreads.shown.borrow().is_none(), "it keeps no more");
    }
}
