// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, DevicePixels, Edges,
    HitboxId, Hsla, LayoutId, NativeViewId, Path, PathTiles, Pixels, Point, Radians, ScaledPixels,
    Size, bounds_tree::BoundsTree, point, radians, size,
};
use gpui_util::collections::FxHashMap;
use smallvec::{SmallVec, smallvec};
use std::{cell::RefCell, fmt::Debug, iter::Peekable, mem, ops::Range, rc::Rc, slice};

#[expect(missing_docs)]
pub type DrawOrder = u32;

/// A boolean stored as a `u32` so that GPU-facing structs contain no
/// compiler-inserted padding bytes, which would be undefined behavior to
/// reinterpret as `&[u8]` when writing instance buffers. Guaranteed to be
/// `0` or `1` by construction; shaders read it as a `u32`/`uint`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct PaddedBool32(u32);

impl From<bool> for PaddedBool32 {
    fn from(value: bool) -> Self {
        PaddedBool32(value as u32)
    }
}

impl PaddedBool32 {
    /// The wrapped boolean.
    pub fn as_bool(self) -> bool {
        self.0 != 0
    }
}

/// What was painted with one place in the drawing order, by kind and texture.
struct Layer {
    primitives: Vec<Held>,
    /// The box around all that shows of it, but for what clips it from around it.
    bounds: Bounds<ScaledPixels>,
    max_kind: PrimitiveKind,
    max_shared_kind: PrimitiveKind,
}

/// What a frame shows. It is painted as a tree: each view that keeps its drawing, and each element
/// that floats, has what it painted in a [`Painting`] of its own, which the one around it holds as
/// one operation. The lists of primitives are sorted out of that for whoever draws the scene whole.
#[derive(Default)]
#[expect(missing_docs)]
pub struct Scene {
    /// What is painted now: the window's own, or that of the innermost view being painted.
    painted: Painting,
    /// What is painted around that, the outermost first, each with what clips the one in it.
    around: Vec<(Option<ContentMask<ScaledPixels>>, Painting)>,
    /// The box around all that was painted since a view last set it, what was clipped away too.
    pub(crate) reach: Bounds<ScaledPixels>,
    /// Whether the lists below show what is painted.
    is_sorted: bool,
    primitive_bounds: BoundsTree,
    pub shadows: Vec<Shadow>,
    pub quads: Vec<Quad>,
    pub paths: Vec<PaintedPath>,
    pub underlines: Vec<Underline>,
    pub monochrome_sprites: Vec<MonochromeSprite>,
    pub subpixel_sprites: Vec<SubpixelSprite>,
    pub polychrome_sprites: Vec<PolychromeSprite>,
    pub surfaces: Vec<PaintSurface>,
    pub native_views: Vec<PaintNativeView>,
}

/// What was painted, in its order and at the places it was painted at.
#[derive(Default)]
struct Painting {
    operations: Vec<PaintOperation>,
    grounds: Vec<Ground>,
    /// Which of the operations are the paintings it holds.
    holds: Vec<usize>,
    /// The layers begun since the outermost one that is open, and which of them are open.
    layers: Vec<Layer>,
    open: Vec<usize>,
    /// The box around all that shows of it, but for what clips it from around it.
    bounds: Bounds<ScaledPixels>,
    foreign: Foreign,
    /// How far scrolls had what it stands in, and it along, as it was painted alone.
    taken: Point<ScaledPixels>,
}

/// What a painting shows that stands where it was laid out, whatever it is painted through.
#[derive(Clone, Copy, Default)]
struct Foreign {
    surface: bool,
    native_view: bool,
}

/// A quad over all of an element's box, which follows that where the view it is in keeps its drawing at
/// another size.
struct Ground {
    of: LayoutId,
    /// The corners', before the box held them in.
    radii: Corners<Pixels>,
    /// Which of the operations it is.
    at: usize,
}

/// A view's painting where the one around it holds it. Whoever paints that one anew without the
/// view painting puts it there again, and a new painting of the view alone takes its place in it.
#[derive(Clone, Default)]
pub(crate) struct Placed {
    painting: Rc<RefCell<Painting>>,
    /// How it was taken from where it was painted.
    way: Way,
    /// What clips it from around it. None for what floats.
    clip: Option<ContentMask<ScaledPixels>>,
}

/// Where the boxes of some elements are now that did not go along with the drawing they are in.
pub(crate) struct Refit {
    pub(crate) now: FxHashMap<LayoutId, NowAt>,
    pub(crate) scale_factor: f32,
}

/// The box of an element, and what a quad over all of it is painted over.
pub(crate) struct NowAt {
    pub(crate) size: Size<Pixels>,
    pub(crate) painted: Bounds<ScaledPixels>,
}

/// The way from where something was painted to where it stands: made larger or smaller, then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Way {
    scale: f32,
    by: Point<ScaledPixels>,
    /// It is painted through another transformation there, so the way is one for what it shows and
    /// not a move by whole pixels.
    is_through: bool,
}

/// Where what is in a painting stands, and what clips it.
#[derive(Clone, Copy, Default)]
struct Standing {
    way: Way,
    clip: Option<ContentMask<ScaledPixels>>,
}

/// One step of what a painting shows.
enum Shown<'a> {
    Primitive(&'a Primitive),
    Layer(&'a Layer),
}

/// What a scene shows in some boxes, laid one under another as a scene of its own: rendered in one
/// pass, each is then copied to where it stands.
#[derive(Default)]
pub struct SceneParts {
    /// The boxes as they are laid.
    pub scene: Scene,
    /// Each box, and the corner it is laid at.
    pub laid: Vec<(Bounds<ScaledPixels>, Point<ScaledPixels>)>,
    /// The size of all that is laid.
    pub size: Size<DevicePixels>,
}

/// Adds `region` to `boxes`, of which none lies over another: those it lies over become one with it.
pub fn add_apart(boxes: &mut Vec<Bounds<ScaledPixels>>, mut region: Bounds<ScaledPixels>) {
    if region.is_empty() {
        return;
    }
    while let Some(over) = boxes.iter().position(|other| other.intersects(&region)) {
        region = region.union(&boxes.swap_remove(over));
    }
    boxes.push(region);
}

#[expect(missing_docs)]
impl Scene {
    pub fn clear(&mut self) {
        self.painted = Painting::default();
        self.around.clear();
        self.reach = Bounds::default();
        self.unsort();
    }

    fn unsort(&mut self) {
        self.is_sorted = false;
        self.primitive_bounds.clear();
        self.paths.clear();
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.subpixel_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
        self.native_views.clear();
    }

    /// How many operations the innermost view being painted has painted.
    pub fn len(&self) -> usize {
        self.painted.operations.len()
    }

    pub fn push_layer(&mut self) {
        self.painted.open.push(self.painted.layers.len());
        self.painted.layers.push(Layer::new());
    }

    pub fn pop_layer(&mut self) {
        self.painted.open.pop();
        if self.painted.open.is_empty() {
            self.painted.put_layers_down();
            self.painted.layers.clear();
        }
    }

    /// Draws `primitive` as it is.
    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        self.hold(Held {
            primitive: primitive.into(),
            is_cut: false,
        });
    }

    /// Draws `quad` by the parts of it that anything shows in, if there are any.
    pub(crate) fn insert_quad(&mut self, quad: Quad) {
        if !quad.is_invisible() {
            self.hold(Held::cut(quad));
        }
    }

    fn hold(&mut self, held: Held) {
        let primitive = &held.primitive;
        let painted = primitive.painted_bounds();
        self.reach = self.reach.join(&painted);
        let bounds = painted.intersect(&primitive.content_mask().bounds);
        if bounds.is_empty() {
            return;
        }
        let kind = primitive.kind();
        let foreign = Foreign {
            surface: kind == PrimitiveKind::Surface,
            native_view: kind == PrimitiveKind::NativeView,
        };
        self.painted.takes_in(bounds, foreign);
        match self.painted.open.last() {
            Some(layer) => self.painted.layers[*layer].takes_in(held, bounds),
            None => self.painted.operations.push(PaintOperation::Held(held)),
        }
    }

    /// Paints the ground of the element `of`. It is held where nothing of it shows too, as its box may
    /// come to be larger.
    pub(crate) fn insert_ground(&mut self, of: LayoutId, quad: Quad, radii: Corners<Pixels>) {
        let painted = quad.transformation.transform_bounds(quad.bounds);
        self.reach = self.reach.join(&painted);
        let shown = painted.intersect(&quad.content_mask.bounds);
        if !shown.is_empty() {
            self.painted.takes_in(shown, Foreign::default());
        }
        self.painted.put_layers_down();
        let at = self.painted.operations.len();
        self.painted.grounds.push(Ground { of, radii, at });
        (self.painted.operations).push(PaintOperation::Held(Held::cut(quad)));
    }

    /// Begins what a view paints, up to [`Self::end_painting`]. What clips it is kept apart from the
    /// clip of each primitive, as a scroll moves the one under the other.
    pub(crate) fn begin_painting(&mut self, clip: Option<ContentMask<ScaledPixels>>) {
        self.around.push((clip, mem::take(&mut self.painted)));
    }

    pub(crate) fn end_painting(&mut self) -> Placed {
        let (clip, around) = self.around.pop().unwrap_or_default();
        let painting = mem::replace(&mut self.painted, around);
        debug_assert!(painting.open.is_empty(), "unbalanced scene layers");
        let placed = Placed {
            painting: Rc::new(RefCell::new(painting)),
            way: Way::default(),
            clip,
        };
        self.place(placed.clone());
        placed
    }

    /// Ends what was begun to be painted, and shows none of it.
    pub(crate) fn give_up_painting(&mut self) {
        let (_, around) = self.around.pop().unwrap_or_default();
        self.painted = around;
    }

    /// Holds what a view painted before in what is painted now.
    pub(crate) fn place(&mut self, placed: Placed) {
        let standing = Standing::default().of(&placed);
        let painting = placed.painting.borrow();
        let bounds = standing.shows(painting.bounds);
        self.painted.takes_in(bounds, painting.foreign);
        drop(painting);
        self.painted.put_layers_down();
        let at = self.painted.operations.len();
        self.painted.holds.push(at);
        self.painted
            .operations
            .push(PaintOperation::Painting(placed));
    }

    /// Lays what shows of a painting that stands as `standing`, in its place in the drawing order.
    fn show(&mut self, painting: &Painting, standing: Standing) {
        painting.show(standing, &mut |shown, standing, bounds| match shown {
            Shown::Primitive(primitive) => {
                let kind = primitive.kind();
                let order = self
                    .primitive_bounds
                    .insert(bounds, kind, kind.max_shared_kind());
                self.lay(primitive, standing, order);
            }
            Shown::Layer(layer) => {
                let order =
                    self.primitive_bounds
                        .insert(bounds, layer.max_kind, layer.max_shared_kind);
                for held in &layer.primitives {
                    held.parts(standing.way, |part| self.lay(part, standing, order));
                }
            }
        });
    }

    fn lay(&mut self, primitive: &Primitive, standing: Standing, order: DrawOrder) {
        let clip = standing.clips(*primitive.content_mask());
        let painted = standing.way.taken(primitive.painted_bounds());
        if painted.intersect(&clip.bounds).is_empty() {
            return;
        }
        let at = Laid {
            way: standing.way,
            clip,
            order,
        };
        match primitive {
            Primitive::Shadow(shadow) => self.shadows.push(Shadow {
                shape_bounds: at.laid(shadow.shape_bounds),
                ..shadow.laid(at)
            }),
            Primitive::Quad(quad) => self.quads.push(quad.laid(at)),
            Primitive::Path(path) => self.paths.push(path.laid(at)),
            Primitive::Underline(underline) => self.underlines.push(underline.laid(at)),
            Primitive::MonochromeSprite(sprite) => self.monochrome_sprites.push(sprite.laid(at)),
            Primitive::SubpixelSprite(sprite) => self.subpixel_sprites.push(sprite.laid(at)),
            Primitive::PolychromeSprite(sprite) => self.polychrome_sprites.push(sprite.laid(at)),
            Primitive::Surface(surface) => self.surfaces.push(PaintSurface {
                order,
                bounds: at.laid(surface.bounds),
                content_mask: clip,
                ..surface.clone()
            }),
            Primitive::NativeView(native_view) => self.native_views.push(PaintNativeView {
                order,
                bounds: at.laid(native_view.bounds),
                content_mask: clip,
                ..*native_view
            }),
        }
    }

    /// Puts what `part` painted in the place of what the view painted that stands as `placed` in
    /// `around`, the outermost first. Answers the box that shows other than it did: all that either
    /// of them shows. None where a native view is among them, which the platform places as the
    /// whole window is shown.
    pub(crate) fn graft(
        &mut self,
        around: &[Placed],
        placed: &Placed,
        part: &mut Scene,
    ) -> Option<Bounds<ScaledPixels>> {
        let within = (around.iter()).fold(Standing::default(), |within, outer| within.of(outer));
        let shown = || {
            let painting = placed.painting.borrow();
            let shown = within.of(placed).shows(painting.bounds);
            (!painting.foreign.native_view).then_some(shown)
        };
        let was = shown();
        let mut painting = mem::take(&mut part.painted);
        painting.taken = within.way.by() + placed.way.by();
        let (mut bounds, foreign) = (painting.bounds, painting.foreign);
        placed.painting.replace(painting);
        let mut inner = placed;
        for outer in around.iter().rev() {
            bounds = Standing::default().of(inner).shows(bounds);
            (outer.painting.borrow_mut()).takes_in(bounds, foreign);
            inner = outer;
        }
        self.is_sorted = false;
        was.zip(shown()).map(|(was, is)| was.join(&is))
    }

    /// Sorts what was painted where that was not done since it last was, for whoever draws the
    /// scene whole.
    pub(crate) fn settle(&mut self) {
        if !self.is_sorted {
            self.finish();
        }
    }

    /// The scene with its lists sorted, for a test that looks at them as it paints.
    #[cfg(test)]
    pub(crate) fn sorted(&mut self) -> &Self {
        self.finish();
        self
    }

    /// What the scene shows in each of `regions`, which are of whole pixels.
    pub fn parts(&self, regions: &[Bounds<ScaledPixels>]) -> SceneParts {
        let mut laid = Vec::with_capacity(regions.len());
        let mut taken: Size<ScaledPixels> = Size::default();
        for region in regions {
            laid.push((*region, point(ScaledPixels(0.), taken.height)));
            taken.width = taken.width.max(region.size.width);
            taken.height += region.size.height;
        }
        let mut scene = Scene::default();
        for (region, at) in &laid {
            let clip = ContentMask {
                bounds: Bounds::new(*at, region.size),
            };
            let standing = Standing {
                way: Way::moved(*at - region.origin),
                clip: Some(clip),
            };
            scene.show(&self.painted, standing);
        }
        scene.sort(&self.painted);
        SceneParts {
            scene,
            laid,
            size: taken.map(|side| DevicePixels(side.0 as i32)),
        }
    }

    pub fn finish(&mut self) {
        debug_assert!(self.around.is_empty(), "a view's painting never ended");
        debug_assert!(self.painted.open.is_empty(), "unbalanced scene layers");
        self.unsort();
        let painted = mem::take(&mut self.painted);
        self.show(&painted, Standing::default());
        self.sort(&painted);
        self.painted = painted;
    }

    /// Drops what shows of a native view elsewhere than where `painted` first has it, because a platform
    /// view can only be in one place. Each box the scene shows `painted` in keeps what it has of that.
    fn keep_native_views_painted_first(&mut self, painted: &Painting) {
        if self.native_views.is_empty() {
            return;
        }
        let first = painted.native_views_painted_first();
        (self.native_views)
            .retain(|native_view| first.contains(&(native_view.id, native_view.hitbox_id)));
    }

    /// Sorts the lists, which show `painted`.
    fn sort(&mut self, painted: &Painting) {
        self.is_sorted = true;
        self.keep_native_views_painted_first(painted);
        sort_by_key(&mut self.shadows, |shadow| (shadow.order, 0));
        sort_by_key(&mut self.quads, |quad| (quad.order, 0));
        sort_by_key(&mut self.paths, |path| (path.order, 0));
        sort_by_key(&mut self.underlines, |underline| (underline.order, 0));
        sort_by_key(&mut self.monochrome_sprites, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_by_key(&mut self.subpixel_sprites, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_by_key(&mut self.polychrome_sprites, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_by_key(&mut self.surfaces, |surface| (surface.order, 0));
        sort_by_key(&mut self.native_views, |native_view| (native_view.order, 0));
    }

    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub fn batches(&self) -> impl Iterator<Item = PrimitiveBatch> + '_ {
        BatchIterator {
            shadows_start: 0,
            shadows_iter: self.shadows.iter().peekable(),
            quads_start: 0,
            quads_iter: self.quads.iter().peekable(),
            paths_start: 0,
            paths_iter: self.paths.iter().peekable(),
            underlines_start: 0,
            underlines_iter: self.underlines.iter().peekable(),
            monochrome_sprites_start: 0,
            monochrome_sprites_iter: self.monochrome_sprites.iter().peekable(),
            subpixel_sprites_start: 0,
            subpixel_sprites_iter: self.subpixel_sprites.iter().peekable(),
            polychrome_sprites_start: 0,
            polychrome_sprites_iter: self.polychrome_sprites.iter().peekable(),
            surfaces_start: 0,
            surfaces_iter: self.surfaces.iter().peekable(),
            native_views_start: 0,
            native_views_iter: self.native_views.iter().peekable(),
        }
    }
}

/// Sorts the runs of one key each and copies those, since layers lay many primitives in one: they are
/// large and mostly stand in order. Ties keep the order they were painted in.
fn sort_by_key<T: Clone>(primitives: &mut Vec<T>, key: impl Fn(&T) -> (u32, u32)) {
    if primitives.is_sorted_by_key(&key) {
        return;
    }
    let mut runs: Vec<_> = primitives.chunk_by(|a, b| key(a) == key(b)).collect();
    runs.sort_by_key(|run| key(&run[0]));
    *primitives = runs.concat();
}

/// The depth step between consecutive quads in a frame with `quad_count` quads.
pub fn quad_depth_scale(quad_count: usize) -> f32 {
    let denominator = (quad_count.min((1 << 24) - 1) + 1).next_power_of_two();
    1.0 / denominator as f32
}

/// Maps a quad's index in [`Scene::quads`] to depth, with greater values closer.
pub fn quad_depth(quad_id: u32, scale: f32) -> f32 {
    ((quad_id + 1) as f32 * scale).min(1.0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Default)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveKind {
    Shadow,
    #[default]
    Quad,
    Path,
    Underline,
    MonochromeSprite,
    SubpixelSprite,
    PolychromeSprite,
    Surface,
    NativeView,
}

impl PrimitiveKind {
    /// We guarantee that overlapping primitives are drawn in paint order.
    /// But, to improve GPU draw batching, the renderer sorts primitives that
    /// share a draw order by kind, then by atlas texture, and only then in
    /// paint order. So, a primitive can only share the draw order of the
    /// topmost primitive it overlaps if that primitive's kind is at most the
    /// one returned here. Otherwise, it needs a new draw order.
    fn max_shared_kind(self) -> Self {
        match self {
            Self::MonochromeSprite => Self::Underline,
            Self::SubpixelSprite => Self::MonochromeSprite,
            Self::PolychromeSprite => Self::SubpixelSprite,
            kind => kind,
        }
    }
}

/// A primitive as it was painted.
struct Held {
    primitive: Primitive,
    /// A quad that is drawn by its strips ([`Quad::strips`]). It is held whole, as those are cut by
    /// where it is shown.
    is_cut: bool,
}

impl Held {
    fn cut(quad: Quad) -> Self {
        Self {
            primitive: Primitive::Quad(quad),
            is_cut: true,
        }
    }

    /// Goes through what it is drawn by where it stands this `way` from where it was painted.
    fn parts(&self, way: Way, mut see: impl FnMut(&Primitive)) {
        match &self.primitive {
            Primitive::Quad(quad) if self.is_cut => {
                let strips = quad.strips(way.is_through).into_iter();
                strips.map(Primitive::Quad).for_each(|strip| see(&strip));
            }
            primitive => see(primitive),
        }
    }
}

enum PaintOperation {
    Held(Held),
    Layer(Layer),
    /// What a view in it painted.
    Painting(Placed),
}

impl Layer {
    fn new() -> Self {
        Self {
            primitives: Vec::new(),
            bounds: Bounds::default(),
            max_kind: PrimitiveKind::Shadow,
            max_shared_kind: PrimitiveKind::NativeView,
        }
    }

    fn takes_in(&mut self, held: Held, bounds: Bounds<ScaledPixels>) {
        let kind = held.primitive.kind();
        self.bounds = self.bounds.join(&bounds);
        self.max_kind = self.max_kind.max(kind);
        self.max_shared_kind = self.max_shared_kind.min(kind.max_shared_kind());
        self.primitives.push(held);
    }

    /// The layers it is drawn as. Its primitives are drawn by kind and not in the order they were
    /// painted, and a native view erases what is drawn before it, so it is one for what was painted
    /// before each view, one for the view, and one for what was painted after.
    fn around_native_views(self) -> SmallVec<[Self; 1]> {
        let has_native_view = self.max_kind == PrimitiveKind::NativeView;
        if !has_native_view {
            return smallvec![self];
        }
        let mut parts: SmallVec<[Self; 1]> = smallvec![Self::new()];
        for held in self.primitives {
            let bounds = held.primitive.clipped_bounds();
            let is_native_view = held.primitive.kind() == PrimitiveKind::NativeView;
            if is_native_view {
                parts.push(Self::new());
            }
            if let Some(part) = parts.last_mut() {
                part.takes_in(held, bounds);
            }
            if is_native_view {
                parts.push(Self::new());
            }
        }
        parts
    }
}

impl Painting {
    fn takes_in(&mut self, bounds: Bounds<ScaledPixels>, foreign: Foreign) {
        self.bounds = self.bounds.join(&bounds);
        self.foreign.surface |= foreign.surface;
        self.foreign.native_view |= foreign.native_view;
    }

    /// Puts down what the open layers have so far, and the layers in them, under what is painted next.
    fn put_layers_down(&mut self) {
        for layer in &mut self.layers {
            for mut layer in mem::replace(layer, Layer::new()).around_native_views() {
                if !layer.primitives.is_empty() {
                    let by_texture =
                        |held: &Held| (held.primitive.kind(), held.primitive.texture());
                    layer.primitives.sort_by_key(by_texture);
                    self.operations.push(PaintOperation::Layer(layer));
                }
            }
        }
    }

    /// Has each ground in the painting, which stands as `standing`, lie where `boxes` has its box now,
    /// if it is among them. Answers the box around what shows of them.
    fn refit_grounds(&mut self, standing: Standing, boxes: &Refit) -> Bounds<ScaledPixels> {
        let mut shown = Bounds::default();
        for Ground { of, radii, at } in &self.grounds {
            let now = boxes.now.get(of).zip(self.operations.get_mut(*at));
            let Some((now, PaintOperation::Held(held))) = now else {
                continue;
            };
            let Primitive::Quad(quad) = &mut held.primitive else {
                continue;
            };
            quad.bounds = now.painted - standing.way.by();
            let radii = radii.clamp_radii_for_quad_size(now.size);
            quad.corner_radii = radii.scale(boxes.scale_factor);
            let painted = quad.transformation.transform_bounds(quad.bounds);
            shown = shown.join(&painted.intersect(&quad.content_mask.bounds));
        }
        self.takes_in(shown, Foreign::default());
        shown
    }

    /// The same, with each ground in the paintings it holds.
    fn refit(&mut self, standing: Standing, boxes: &Refit) {
        self.refit_grounds(standing, boxes);
        let mut shown = Bounds::default();
        for at in &self.holds {
            let Some(PaintOperation::Painting(placed)) = self.operations.get(*at) else {
                continue;
            };
            let (within, own) = (standing.of(placed), Standing::default().of(placed));
            let mut painting = placed.painting.borrow_mut();
            painting.refit(within, boxes);
            shown = shown.join(&own.shows(painting.bounds));
        }
        self.takes_in(shown, Foreign::default());
    }

    /// Goes through what shows of the painting, which stands as `standing`, with where each step stands
    /// and the box that shows of it.
    fn show(&self, standing: Standing, see: &mut dyn FnMut(Shown, Standing, Bounds<ScaledPixels>)) {
        for operation in &self.operations {
            let mut step = |shown: Shown, bounds: Bounds<ScaledPixels>| {
                let bounds = standing.shows(bounds);
                if !bounds.is_empty() {
                    see(shown, standing, bounds);
                }
            };
            match operation {
                PaintOperation::Held(held) => held.parts(standing.way, |part| {
                    step(Shown::Primitive(part), part.clipped_bounds());
                }),
                PaintOperation::Layer(layer) => step(Shown::Layer(layer), layer.bounds),
                PaintOperation::Painting(placed) => {
                    let painting = placed.painting.borrow();
                    let standing = standing.of(placed);
                    if !standing.shows(painting.bounds).is_empty() {
                        painting.show(standing, see);
                    }
                }
            }
        }
    }

    /// Each native view that shows, with its hitbox where it was painted first. That one takes the
    /// view's mouse input. It isn't always the first in the drawing order, which depends on what each
    /// occurrence overlaps.
    fn native_views_painted_first(&self) -> Vec<(NativeViewId, HitboxId)> {
        let mut first: Vec<(NativeViewId, HitboxId)> = Vec::new();
        self.show(Standing::default(), &mut |shown, _, _| {
            let mut see = |primitive: &Primitive| {
                if let Primitive::NativeView(native_view) = primitive
                    && !first.iter().any(|(id, _)| *id == native_view.id)
                {
                    first.push((native_view.id, native_view.hitbox_id));
                }
            };
            match shown {
                Shown::Primitive(primitive) => see(primitive),
                Shown::Layer(layer) => {
                    (layer.primitives.iter()).for_each(|held| see(&held.primitive));
                }
            }
        });
        first
    }
}

impl Placed {
    /// The painting as it stands once scrolls have the view `scrolled` from where it was drawn,
    /// in what is painted now.
    pub(crate) fn scrolled_to(
        &self,
        scrolled: Point<ScaledPixels>,
        clip: Option<ContentMask<ScaledPixels>>,
    ) -> Self {
        self.taken_to(Way::moved(scrolled), clip)
    }

    /// The same, once it is taken this `way` from there.
    pub(crate) fn taken_to(&self, way: Way, clip: Option<ContentMask<ScaledPixels>>) -> Self {
        let taken = self.painting.borrow().taken;
        Self {
            painting: self.painting.clone(),
            way: Way {
                by: way.by + taken.map(|by| ScaledPixels(by.0 * way.scale)),
                ..way
            },
            clip,
        }
    }

    /// Whether it stands through another transformation than it was painted through.
    pub(crate) fn is_through_another(&self) -> bool {
        self.way.is_through
    }

    /// Whether a transformation reaches all that it shows.
    pub(crate) fn is_all_transformed(&self) -> bool {
        let Foreign {
            surface,
            native_view,
        } = self.painting.borrow().foreign;
        !surface && !native_view
    }

    /// Has each ground in it, and in what it holds, follow its box to where that is now.
    pub(crate) fn refit(&self, boxes: &Refit) {
        let standing = Standing::default().of(self);
        self.painting.borrow_mut().refit(standing, boxes);
    }

    /// Has each ground in it, but for what it holds, follow its box to where that is now. Answers the
    /// box around what shows of them, where it was drawn.
    pub(crate) fn refit_its_own(&self, boxes: &Refit) -> Bounds<ScaledPixels> {
        let standing = Standing::default().of(self);
        let mut painting = self.painting.borrow_mut();
        painting.refit_grounds(standing, boxes) - painting.taken
    }

    /// Which of its operations is what a view in it painted, which it holds as `placed`.
    pub(crate) fn holds_at(&self, placed: &Self) -> Option<usize> {
        let painting = self.painting.borrow();
        let holds = |at: &usize| match painting.operations.get(*at) {
            Some(PaintOperation::Painting(held)) => Rc::ptr_eq(&held.painting, &placed.painting),
            _ => false,
        };
        painting.holds.iter().copied().find(holds)
    }

    /// Holds what a view in it paints now, which stands in the window as `placed`, in the place of its
    /// operation `at`. Answers how that stands in it.
    pub(crate) fn hold(&self, at: usize, placed: &Self) -> Self {
        let by = Standing::default().of(self).way.by();
        let held = Self {
            painting: placed.painting.clone(),
            way: Way::moved(placed.way.by() - by),
            clip: placed.clip.map(|clip| ContentMask {
                bounds: clip.bounds - by,
            }),
        };
        let mut painting = self.painting.borrow_mut();
        let inner = held.painting.borrow();
        let shown = Standing::default().of(&held).shows(inner.bounds);
        painting.takes_in(shown, inner.foreign);
        drop(inner);
        if let Some(operation) = painting.operations.get_mut(at) {
            *operation = PaintOperation::Painting(held.clone());
        }
        held
    }

    /// The box around what shows of it, where it was drawn.
    pub(crate) fn drawn_box(&self) -> Bounds<ScaledPixels> {
        let painting = self.painting.borrow();
        painting.bounds - painting.taken
    }
}

impl Default for Way {
    fn default() -> Self {
        Self::moved(Point::default())
    }
}

impl Way {
    fn moved(by: Point<ScaledPixels>) -> Self {
        Self {
            scale: 1.,
            by,
            is_through: false,
        }
    }

    /// The way from where `was` has something to where `now` has it, which is laid out `by` from where
    /// it was then. None where either of them turns it: what was painted for one is not what is for the
    /// other then.
    pub(crate) fn between(
        was: TransformationMatrix,
        now: TransformationMatrix,
        by: Point<ScaledPixels>,
    ) -> Option<Self> {
        let (was_scale, now_scale) = (was.upright_scale()?, now.upright_scale()?);
        let scale = now_scale / was_scale;
        let along = |was: f32, by: ScaledPixels, now: f32| {
            ScaledPixels(now + now_scale * by.0 - scale * was)
        };
        let (was, now) = (was.translation, now.translation);
        Some(Self {
            scale,
            by: point(along(was[0], by.x, now[0]), along(was[1], by.y, now[1])),
            is_through: true,
        })
    }

    /// Where `bounds` come to lie on it.
    pub(crate) fn taken(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        match self.is_through {
            true => self.as_transformation().transform_bounds(bounds),
            false => bounds + self.by,
        }
    }

    /// How far it goes, for what is only moved.
    fn by(&self) -> Point<ScaledPixels> {
        debug_assert!(
            !self.is_through,
            "what is painted through another is not only moved"
        );
        self.by
    }

    /// The way of what goes `inner` in something that goes this one.
    fn around(self, inner: Self) -> Self {
        let along = |inner: ScaledPixels| ScaledPixels(self.scale * inner.0);
        Self {
            scale: self.scale * inner.scale,
            by: self.by + inner.by.map(along),
            is_through: self.is_through || inner.is_through,
        }
    }

    fn as_transformation(&self) -> TransformationMatrix {
        TransformationMatrix {
            rotation_scale: [[self.scale, 0.], [0., self.scale]],
            translation: [self.by.x.0, self.by.y.0],
        }
    }
}

impl Standing {
    /// Where what is in `placed` stands, which itself is in what stands so.
    fn of(self, placed: &Placed) -> Self {
        let (way, taken) = (placed.way, placed.painting.borrow().taken);
        let way = Way {
            by: way.by - taken.map(|by| ScaledPixels(by.0 * way.scale)),
            ..way
        };
        Self {
            way: self.way.around(way),
            clip: match placed.clip {
                Some(clip) => Some(self.clips(clip)),
                None => self.clip,
            },
        }
    }

    /// What clips something in it that `clip` clips there.
    fn clips(&self, mut clip: ContentMask<ScaledPixels>) -> ContentMask<ScaledPixels> {
        clip.bounds = self.way.taken(clip.bounds);
        match &self.clip {
            Some(around) => clip.intersect(around),
            None => clip,
        }
    }

    /// What shows of the box around what is in it.
    fn shows(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        let bounds = self.way.taken(bounds);
        self.clip
            .map_or(bounds, |clip| bounds.intersect(&clip.bounds))
    }
}

#[derive(Clone, Debug)]
#[expect(missing_docs)]
pub enum Primitive {
    Shadow(Shadow),
    Quad(Quad),
    Path(PaintedPath),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    SubpixelSprite(SubpixelSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
    NativeView(PaintNativeView),
}

#[expect(missing_docs)]
impl Primitive {
    pub(crate) fn kind(&self) -> PrimitiveKind {
        match self {
            Primitive::Shadow(_) => PrimitiveKind::Shadow,
            Primitive::Quad(_) => PrimitiveKind::Quad,
            Primitive::Path(_) => PrimitiveKind::Path,
            Primitive::Underline(_) => PrimitiveKind::Underline,
            Primitive::MonochromeSprite(_) => PrimitiveKind::MonochromeSprite,
            Primitive::SubpixelSprite(_) => PrimitiveKind::SubpixelSprite,
            Primitive::PolychromeSprite(_) => PrimitiveKind::PolychromeSprite,
            Primitive::Surface(_) => PrimitiveKind::Surface,
            Primitive::NativeView(_) => PrimitiveKind::NativeView,
        }
    }

    pub fn bounds(&self) -> &Bounds<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.bounds,
            Primitive::Quad(quad) => &quad.bounds,
            Primitive::Path(path) => &path.bounds,
            Primitive::Underline(underline) => &underline.bounds,
            Primitive::MonochromeSprite(sprite) => &sprite.bounds,
            Primitive::SubpixelSprite(sprite) => &sprite.bounds,
            Primitive::PolychromeSprite(sprite) => &sprite.bounds,
            Primitive::Surface(surface) => &surface.bounds,
            Primitive::NativeView(native_view) => &native_view.bounds,
        }
    }

    /// The box the primitive covers once its transformation is applied.
    pub fn painted_bounds(&self) -> Bounds<ScaledPixels> {
        let transformation = match self {
            Primitive::Shadow(shadow) => shadow.transformation,
            Primitive::Quad(quad) => quad.transformation,
            Primitive::Underline(underline) => underline.transformation,
            Primitive::MonochromeSprite(sprite) => sprite.transformation,
            Primitive::SubpixelSprite(sprite) => sprite.transformation,
            Primitive::PolychromeSprite(sprite) => sprite.transformation,
            Primitive::Path(_) | Primitive::Surface(_) | Primitive::NativeView(_) => {
                TransformationMatrix::unit()
            }
        };
        transformation.transform_bounds(*self.bounds())
    }

    fn clipped_bounds(&self) -> Bounds<ScaledPixels> {
        self.painted_bounds().intersect(&self.content_mask().bounds)
    }

    fn texture(&self) -> u32 {
        match self {
            Primitive::MonochromeSprite(sprite) => sprite.tile.texture_id.index,
            Primitive::SubpixelSprite(sprite) => sprite.tile.texture_id.index,
            Primitive::PolychromeSprite(sprite) => sprite.tile.texture_id.index,
            _ => 0,
        }
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.paint.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::SubpixelSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
            Primitive::NativeView(native_view) => &native_view.content_mask,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn content_mask_mut(&mut self) -> &mut ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &mut shadow.content_mask,
            Primitive::Quad(quad) => &mut quad.content_mask,
            Primitive::Path(path) => &mut path.paint.content_mask,
            Primitive::Underline(underline) => &mut underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &mut sprite.content_mask,
            Primitive::SubpixelSprite(sprite) => &mut sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &mut sprite.content_mask,
            Primitive::Surface(surface) => &mut surface.content_mask,
            Primitive::NativeView(native_view) => &mut native_view.content_mask,
        }
    }
}

/// Where a primitive is laid: this `way` from where it was painted, in what clips it there.
#[derive(Clone, Copy)]
struct Laid {
    way: Way,
    clip: ContentMask<ScaledPixels>,
    order: DrawOrder,
}

impl Laid {
    /// Where a box of it lies, before the transformation it is painted through.
    fn laid(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        match self.way.is_through {
            true => bounds,
            false => bounds + self.way.by,
        }
    }

    /// What it is painted through there.
    fn through(&self, transformation: TransformationMatrix) -> TransformationMatrix {
        match self.way.is_through {
            true => self.way.as_transformation().compose(transformation),
            false => transformation.moved(self.way.by),
        }
    }
}

macro_rules! laid_with_what_turns_it {
    ($($kind:ident),*) => {$(
        impl $kind {
            fn laid(&self, at: Laid) -> Self {
                Self {
                    order: at.order,
                    bounds: at.laid(self.bounds),
                    content_mask: at.clip,
                    transformation: at.through(self.transformation),
                    ..*self
                }
            }
        }
    )*};
}

laid_with_what_turns_it!(
    Shadow,
    Quad,
    Underline,
    MonochromeSprite,
    SubpixelSprite,
    PolychromeSprite
);

#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
struct BatchIterator<'a> {
    shadows_start: usize,
    shadows_iter: Peekable<slice::Iter<'a, Shadow>>,
    quads_start: usize,
    quads_iter: Peekable<slice::Iter<'a, Quad>>,
    paths_start: usize,
    paths_iter: Peekable<slice::Iter<'a, PaintedPath>>,
    underlines_start: usize,
    underlines_iter: Peekable<slice::Iter<'a, Underline>>,
    monochrome_sprites_start: usize,
    monochrome_sprites_iter: Peekable<slice::Iter<'a, MonochromeSprite>>,
    subpixel_sprites_start: usize,
    subpixel_sprites_iter: Peekable<slice::Iter<'a, SubpixelSprite>>,
    polychrome_sprites_start: usize,
    polychrome_sprites_iter: Peekable<slice::Iter<'a, PolychromeSprite>>,
    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
    native_views_start: usize,
    native_views_iter: Peekable<slice::Iter<'a, PaintNativeView>>,
}

impl<'a> Iterator for BatchIterator<'a> {
    type Item = PrimitiveBatch;

    fn next(&mut self) -> Option<Self::Item> {
        let mut orders_and_kinds = [
            (
                self.shadows_iter.peek().map(|s| s.order),
                PrimitiveKind::Shadow,
            ),
            (self.quads_iter.peek().map(|q| q.order), PrimitiveKind::Quad),
            (
                self.paths_iter.peek().map(|path| path.order),
                PrimitiveKind::Path,
            ),
            (
                self.underlines_iter.peek().map(|u| u.order),
                PrimitiveKind::Underline,
            ),
            (
                self.monochrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::MonochromeSprite,
            ),
            (
                self.subpixel_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::SubpixelSprite,
            ),
            (
                self.polychrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::PolychromeSprite,
            ),
            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
            (
                self.native_views_iter
                    .peek()
                    .map(|native_view| native_view.order),
                PrimitiveKind::NativeView,
            ),
        ];
        orders_and_kinds.sort_by_key(|(order, kind)| (order.unwrap_or(u32::MAX), *kind));

        let first = orders_and_kinds[0];
        let second = orders_and_kinds[1];
        let (batch_kind, max_order_and_kind) = if first.0.is_some() {
            (first.1, (second.0.unwrap_or(u32::MAX), second.1))
        } else {
            return None;
        };

        match batch_kind {
            PrimitiveKind::Shadow => {
                let shadows_start = self.shadows_start;
                let mut shadows_end = shadows_start + 1;
                self.shadows_iter.next();
                while self
                    .shadows_iter
                    .next_if(|shadow| (shadow.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    shadows_end += 1;
                }
                self.shadows_start = shadows_end;
                Some(PrimitiveBatch::Shadows(shadows_start..shadows_end))
            }
            PrimitiveKind::Quad => {
                let quads_start = self.quads_start;
                let mut quads_end = quads_start + 1;
                self.quads_iter.next();
                while self
                    .quads_iter
                    .next_if(|quad| (quad.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    quads_end += 1;
                }
                self.quads_start = quads_end;
                Some(PrimitiveBatch::Quads(quads_start..quads_end))
            }
            PrimitiveKind::Path => {
                let paths_start = self.paths_start;
                let mut paths_end = paths_start + 1;
                self.paths_iter.next();
                while self
                    .paths_iter
                    .next_if(|path| (path.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    paths_end += 1;
                }
                self.paths_start = paths_end;
                Some(PrimitiveBatch::Paths(paths_start..paths_end))
            }
            PrimitiveKind::Underline => {
                let underlines_start = self.underlines_start;
                let mut underlines_end = underlines_start + 1;
                self.underlines_iter.next();
                while self
                    .underlines_iter
                    .next_if(|underline| (underline.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    underlines_end += 1;
                }
                self.underlines_start = underlines_end;
                Some(PrimitiveBatch::Underlines(underlines_start..underlines_end))
            }
            PrimitiveKind::MonochromeSprite => {
                let texture_id = self.monochrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.monochrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.monochrome_sprites_iter.next();
                while self
                    .monochrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.monochrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::SubpixelSprite => {
                let texture_id = self.subpixel_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.subpixel_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.subpixel_sprites_iter.next();
                while self
                    .subpixel_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.subpixel_sprites_start = sprites_end;
                Some(PrimitiveBatch::SubpixelSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::PolychromeSprite => {
                let texture_id = self.polychrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.polychrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.polychrome_sprites_iter.next();
                while self
                    .polychrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.polychrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::Surface => {
                let surfaces_start = self.surfaces_start;
                let mut surfaces_end = surfaces_start + 1;
                self.surfaces_iter.next();
                while self
                    .surfaces_iter
                    .next_if(|surface| (surface.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    surfaces_end += 1;
                }
                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(surfaces_start..surfaces_end))
            }
            PrimitiveKind::NativeView => {
                let native_views_start = self.native_views_start;
                let mut native_views_end = native_views_start + 1;
                self.native_views_iter.next();
                while self
                    .native_views_iter
                    .next_if(|native_view| (native_view.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    native_views_end += 1;
                }
                self.native_views_start = native_views_end;
                Some(PrimitiveBatch::NativeViews(
                    native_views_start..native_views_end,
                ))
            }
        }
    }
}

#[derive(Debug)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
#[allow(missing_docs)]
pub enum PrimitiveBatch {
    Shadows(Range<usize>),
    Quads(Range<usize>),
    Paths(Range<usize>),
    Underlines(Range<usize>),
    MonochromeSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    SubpixelSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    PolychromeSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    Surfaces(Range<usize>),
    NativeViews(Range<usize>),
}

impl PrimitiveBatch {
    #[expect(missing_docs)]
    pub fn label(&self) -> String {
        match self {
            Self::Shadows(range) => format!("shadows ({})", range.len()),
            Self::Quads(range) => format!("quads ({})", range.len()),
            Self::Paths(range) => format!("paths ({})", range.len()),
            Self::Underlines(range) => format!("underlines ({})", range.len()),
            Self::MonochromeSprites { texture_id, range } => {
                format!(
                    "monochrome sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::SubpixelSprites { texture_id, range } => {
                format!(
                    "subpixel sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::PolychromeSprites { texture_id, range } => {
                format!(
                    "polychrome sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::Surfaces(range) => format!("surfaces ({})", range.len()),
            Self::NativeViews(range) => format!("native views ({})", range.len()),
        }
    }
}

#[derive(Default, Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Quad {
    pub order: DrawOrder,
    pub border_style: BorderStyle,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub background: Background,
    pub border_color: Hsla,
    pub corner_radii: Corners<ScaledPixels>,
    pub border_widths: Edges<ScaledPixels>,
    pub transformation: TransformationMatrix,
    pub pad: [u32; 2], // align to 16 bytes
}

impl Quad {
    /// What it is drawn by: itself, or the parts of it that anything shows in.
    ///
    /// One that is not painted where it stands, as it `is_through` another transformation there, is
    /// whole, as one is that a transformation paints.
    fn strips(self, is_through: bool) -> SmallVec<[Quad; 5]> {
        let has_background = !self.background.is_transparent();
        if !has_background && !self.has_border() {
            return SmallVec::new();
        }

        // Strips split a quad along the axes, so one that is turned, or may be, stays whole.
        let is_turned = is_through || self.transformation != TransformationMatrix::unit();
        let is_rectangle =
            self.border_widths == Edges::default() && self.corner_radii == Corners::default();
        if is_turned || (has_background && is_rectangle) {
            return smallvec![self];
        }

        let plain_border = self.corner_radii == Corners::default()
            && self.border_style == BorderStyle::Solid
            && (!has_background || self.border_color.is_opaque());

        // Splitting off the interior leaves only the strips around it for the
        // border and corner shading.
        let outer_bounds = self.bounds;
        let inner_bounds = if plain_border {
            self.bounds.extend(self.border_widths.map(|width| -*width))
        } else {
            self.interior()
        };

        // A plain border's strips can be plain rectangles of the border color.
        // Otherwise, each strip is the whole quad masked to the strip, so the
        // border, corners and gradients are still shaded relative to the full quad.
        let strip_quad = if plain_border {
            Quad {
                background: self.border_color.into(),
                border_widths: Edges::default(),
                ..self
            }
        } else {
            self
        };

        if inner_bounds.is_empty() {
            return smallvec![strip_quad];
        }

        let background = has_background.then(|| Quad {
            content_mask: ContentMask {
                bounds: self.content_mask.bounds.intersect(&inner_bounds),
            },
            border_widths: Edges::default(),
            corner_radii: Corners::default(),
            ..self
        });

        let strips = [
            // Top
            Bounds::from_corners(
                outer_bounds.origin,
                point(outer_bounds.right(), inner_bounds.top()),
            ),
            // Bottom
            Bounds::from_corners(
                point(outer_bounds.left(), inner_bounds.bottom()),
                outer_bounds.bottom_right(),
            ),
            // Left
            Bounds::from_corners(
                point(outer_bounds.left(), inner_bounds.top()),
                inner_bounds.bottom_left(),
            ),
            // Right
            Bounds::from_corners(
                inner_bounds.top_right(),
                point(outer_bounds.right(), inner_bounds.bottom()),
            ),
        ];
        let strips = strips.into_iter().map(|strip| Quad {
            content_mask: ContentMask {
                bounds: self.content_mask.bounds.intersect(&strip),
            },
            ..strip_quad
        });
        background.into_iter().chain(strips).collect()
    }

    fn has_border(&self) -> bool {
        self.border_widths != Edges::default() && !self.border_color.is_transparent()
    }

    fn is_invisible(&self) -> bool {
        self.background.is_transparent() && !self.has_border()
    }

    /// About the largest box in it that neither its border nor its corners reach.
    fn interior(&self) -> Bounds<ScaledPixels> {
        let size = self.bounds.size;
        let diagonal = (size.width.0 * size.width.0 + size.height.0 * size.height.0).sqrt();
        if diagonal == 0. {
            return Bounds::default();
        }
        // The interior's corners sit on the corner arcs. Taking the angle along
        // the arc whose tangent is the quad's aspect ratio stays within 1% of
        // the largest interior.
        let cos = size.height.0 / diagonal;
        let sin = size.width.0 / diagonal;

        // A corner's inner border edge is a quarter ellipse around the
        // corner's center, with the border widths taken off its radius.
        let corner_inset = |radius: ScaledPixels, width_x: ScaledPixels, width_y: ScaledPixels| {
            point(
                width_x.max(radius - (radius - width_x) * cos),
                width_y.max(radius - (radius - width_y) * sin),
            )
        };

        let radii = &self.corner_radii;
        let widths = &self.border_widths;
        let top_left = corner_inset(radii.top_left, widths.left, widths.top);
        let top_right = corner_inset(radii.top_right, widths.right, widths.top);
        let bottom_right = corner_inset(radii.bottom_right, widths.right, widths.bottom);
        let bottom_left = corner_inset(radii.bottom_left, widths.left, widths.bottom);

        let antialias_inset = point(ScaledPixels(1.0), ScaledPixels(1.0));
        Bounds::from_corners(
            self.bounds.origin
                + point(top_left.x.max(bottom_left.x), top_left.y.max(top_right.y))
                + antialias_inset,
            self.bounds.bottom_right()
                - point(
                    top_right.x.max(bottom_right.x),
                    bottom_left.y.max(bottom_right.y),
                )
                - antialias_inset,
        )
    }
}

impl From<Quad> for Primitive {
    fn from(quad: Quad) -> Self {
        Primitive::Quad(quad)
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Underline {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub thickness: ScaledPixels,
    pub wavy: PaddedBool32,
    pub transformation: TransformationMatrix,
}

impl From<Underline> for Primitive {
    fn from(underline: Underline) -> Self {
        Primitive::Underline(underline)
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Shadow {
    pub order: DrawOrder,
    pub blur_radius: ScaledPixels,
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub shape_bounds: Bounds<ScaledPixels>,
    pub shape_corner_radii: Corners<ScaledPixels>,
    pub inset: PaddedBool32,
    pub pad: u32, // align to 8 bytes
    pub transformation: TransformationMatrix,
}

impl From<Shadow> for Primitive {
    fn from(shadow: Shadow) -> Self {
        Primitive::Shadow(shadow)
    }
}

/// The style of a border.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[repr(C)]
pub enum BorderStyle {
    /// A solid border.
    #[default]
    Solid = 0,
    /// A dashed border.
    Dashed = 1,
}

/// A data type representing a 2 dimensional transformation that can be applied to an element.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TransformationMatrix {
    /// 2x2 matrix containing rotation and scale,
    /// stored row-major
    pub rotation_scale: [[f32; 2]; 2],
    /// translation vector
    pub translation: [f32; 2],
}

impl Eq for TransformationMatrix {}

impl TransformationMatrix {
    /// Moved by `by`, and scaled and turned (in full turns) about `centre`.
    pub fn about(centre: Point<ScaledPixels>, [x, y]: [f32; 2], scale: f32, turns: f32) -> Self {
        Self::unit()
            .translate(centre + point(ScaledPixels(x), ScaledPixels(y)))
            .rotate(radians(turns * std::f32::consts::TAU))
            .scale(size(scale, scale))
            .translate(point(ScaledPixels(-centre.x.0), ScaledPixels(-centre.y.0)))
    }

    /// What this does about a place, done about the place `by` from it.
    fn moved(self, by: Point<ScaledPixels>) -> Self {
        let (was, [[a, b], [c, d]]) = (self.translation, self.rotation_scale);
        Self {
            translation: [
                was[0] + by.x.0 - (a * by.x.0 + b * by.y.0),
                was[1] + by.y.0 - (c * by.x.0 + d * by.y.0),
            ],
            ..self
        }
    }

    /// How many times as large it has what it paints, where it turns and stretches nothing.
    pub(crate) fn upright_scale(&self) -> Option<f32> {
        let [[across, leans], [tilts, down]] = self.rotation_scale;
        let is_upright = leans == 0. && tilts == 0. && across == down && across > 0.;
        is_upright.then_some(across)
    }

    /// The unit matrix, has no effect.
    pub fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    /// Move the origin by a given point
    pub fn translate(self, point: Point<ScaledPixels>) -> Self {
        self.compose(Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [point.x.0, point.y.0],
        })
    }

    /// Clockwise rotation in radians around the origin
    pub fn rotate(self, angle: Radians) -> Self {
        self.compose(Self {
            rotation_scale: [
                [angle.0.cos(), -angle.0.sin()],
                [angle.0.sin(), angle.0.cos()],
            ],
            translation: [0.0, 0.0],
        })
    }

    /// Scale around the origin
    pub fn scale(self, size: Size<f32>) -> Self {
        self.compose(Self {
            rotation_scale: [[size.width, 0.0], [0.0, size.height]],
            translation: [0.0, 0.0],
        })
    }

    /// Perform matrix multiplication with another transformation
    /// to produce a new transformation that is the result of
    /// applying both transformations: first, `other`, then `self`.
    #[inline]
    pub fn compose(self, other: TransformationMatrix) -> TransformationMatrix {
        if other == Self::unit() {
            return self;
        }
        // Perform matrix multiplication
        TransformationMatrix {
            rotation_scale: [
                [
                    self.rotation_scale[0][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][0],
                    self.rotation_scale[0][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][1],
                ],
                [
                    self.rotation_scale[1][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][0],
                    self.rotation_scale[1][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][1],
                ],
            ],
            translation: [
                self.translation[0]
                    + self.rotation_scale[0][0] * other.translation[0]
                    + self.rotation_scale[0][1] * other.translation[1],
                self.translation[1]
                    + self.rotation_scale[1][0] * other.translation[0]
                    + self.rotation_scale[1][1] * other.translation[1],
            ],
        }
    }

    /// The matrix that undoes this one; the unit matrix when this one is singular.
    pub fn inverse(self) -> TransformationMatrix {
        let [[a, b], [c, d]] = self.rotation_scale;
        let determinant = a * d - b * c;
        if determinant == 0.0 {
            return Self::unit();
        }
        let [x, y] = self.translation;
        TransformationMatrix {
            rotation_scale: [
                [d / determinant, -b / determinant],
                [-c / determinant, a / determinant],
            ],
            translation: [(b * y - d * x) / determinant, (c * x - a * y) / determinant],
        }
    }

    /// The smallest bounds that contain `bounds` once it is transformed.
    pub fn transform_bounds(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        if *self == Self::unit() {
            return bounds;
        }
        let corners = [
            bounds.origin,
            bounds.top_right(),
            bounds.bottom_left(),
            bounds.bottom_right(),
        ]
        .map(|corner| {
            let corner = self.map(Point::new(corner.x.0, corner.y.0));
            Point::new(ScaledPixels(corner.x), ScaledPixels(corner.y))
        });
        let [first, rest @ ..] = corners;
        let top_left = rest.iter().fold(first, |min, corner| min.min(corner));
        let bottom_right = rest.iter().fold(first, |max, corner| max.max(corner));
        Bounds::from_corners(top_left, bottom_right)
    }

    pub(crate) fn map(&self, at: Point<f32>) -> Point<f32> {
        let [[xx, xy], [yx, yy]] = self.rotation_scale;
        let [translate_x, translate_y] = self.translation;
        Point::new(
            xx * at.x + xy * at.y + translate_x,
            yx * at.x + yy * at.y + translate_y,
        )
    }

    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {
            for (k, input_cell) in input.iter().enumerate() {
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }
        }
        Point::new(output[0].into(), output[1].into())
    }
}

impl Default for TransformationMatrix {
    fn default() -> Self {
        Self::unit()
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct MonochromeSprite {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub tile: AtlasTile,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub transformation: TransformationMatrix,
}

impl From<MonochromeSprite> for Primitive {
    fn from(sprite: MonochromeSprite) -> Self {
        Primitive::MonochromeSprite(sprite)
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct SubpixelSprite {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub tile: AtlasTile,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub transformation: TransformationMatrix,
}

impl From<SubpixelSprite> for Primitive {
    fn from(sprite: SubpixelSprite) -> Self {
        Primitive::SubpixelSprite(sprite)
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PolychromeSprite {
    pub order: DrawOrder,
    pub pad: u32,
    pub tile: AtlasTile,
    pub grayscale: PaddedBool32,
    pub opacity: f32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub transformation: TransformationMatrix,
}

impl From<PolychromeSprite> for Primitive {
    fn from(sprite: PolychromeSprite) -> Self {
        Primitive::PolychromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub struct PaintSurface {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub image_buffer: objc2_core_foundation::CFRetained<objc2_core_video::CVPixelBuffer>,
}

impl From<PaintSurface> for Primitive {
    fn from(surface: PaintSurface) -> Self {
        Primitive::Surface(surface)
    }
}

/// Where a platform view shows through the scene.
///
/// The view sits beneath the window's rendered content, so the renderer
/// erases everything painted earlier within these bounds, and everything
/// painted later covers the view. The view is therefore treated as opaque.
#[derive(Clone, Copy, Debug)]
pub struct PaintNativeView {
    /// The view's position among the scene's other primitives.
    pub order: DrawOrder,
    /// The view these bounds belong to.
    pub id: NativeViewId,
    /// The hitbox that decides whether a mouse position reaches the view.
    pub hitbox_id: HitboxId,
    /// Where the view is laid out, before clipping.
    pub bounds: Bounds<ScaledPixels>,
    /// The clip applied to the view.
    pub content_mask: ContentMask<ScaledPixels>,
    /// The color to show where the view has not caught up with these bounds,
    /// or a transparent color for none.
    pub background: Hsla,
}

impl From<PaintNativeView> for Primitive {
    fn from(native_view: PaintNativeView) -> Self {
        Primitive::NativeView(native_view)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathCurve {
    pub p0: Point<f32>,
    pub p1: Point<f32>,
    pub a: Point<f32>,
    pub b: Point<f32>,
    pub sign: f32,
    pub pad: u32, // align to 8 bytes
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathPaint {
    /// The path's bounds, in device pixels.
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Background,
    pub even_odd: PaddedBool32,
    pub pad: u32, // align to 8 bytes
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathTile {
    pub paint: u32,
    pub curve_start: u32,
    pub curve_count: u32,
    pub backdrop: i32,
    pub top_left: Point<f32>,
    pub bottom_right: Point<f32>,
    pub reference: Point<f32>,
    pub curves_top_left: Point<f32>,
    pub curves_bottom_right: Point<f32>,
}

#[derive(Clone, Debug)]
#[expect(missing_docs)]
pub struct PaintedPath {
    order: DrawOrder,
    bounds: Bounds<ScaledPixels>,
    /// What it was binned of: tiles hold the curves near them for one size alone.
    path: Path,
    scale_factor: f32,
    transformation: TransformationMatrix,
    tiles: Rc<PathTiles>,
    /// How far from where it was binned it is drawn, in device pixels.
    moved: Point<f32>,
    paint: PathPaint,
}

#[expect(missing_docs)]
impl PaintedPath {
    /// Bins `path` into tiles, to be filled with `color` within `content_mask`.
    pub fn new(
        path: Path,
        scale_factor: f32,
        content_mask: ContentMask<Pixels>,
        color: Background,
    ) -> Self {
        let content_mask = content_mask.scale(scale_factor);
        let through = TransformationMatrix::unit();
        Self::through(path, scale_factor, through, content_mask, color)
    }

    /// As [`Self::new`], with the path as `transformation` draws it in device
    /// pixels.
    pub fn through(
        path: Path,
        scale_factor: f32,
        transformation: TransformationMatrix,
        content_mask: ContentMask<ScaledPixels>,
        color: Background,
    ) -> Self {
        let mut tiles = match transformation == TransformationMatrix::unit() {
            true => path.bin(scale_factor),
            false => path.transformed(scale_factor, transformation).bin(1.0),
        };
        tiles.retain_visible(content_mask.bounds);
        let paint = PathPaint {
            bounds: tiles.bounds(),
            content_mask,
            color,
            even_odd: path.even_odd().into(),
            pad: 0,
        };
        Self {
            order: 0,
            bounds: tiles.painted_bounds(),
            path,
            scale_factor,
            transformation,
            tiles: Rc::new(tiles),
            moved: Point::default(),
            paint,
        }
    }

    fn laid(&self, at: Laid) -> Self {
        if at.way.is_through {
            let (path, through) = (self.path.clone(), at.through(self.transformation));
            return Self {
                order: at.order,
                ..Self::through(path, self.scale_factor, through, at.clip, self.paint.color)
            };
        }
        let by = at.way.by;
        Self {
            order: at.order,
            bounds: self.bounds + by,
            path: self.path.clone(),
            tiles: self.tiles.clone(),
            moved: self.moved + point(by.x.0, by.y.0),
            paint: PathPaint {
                bounds: self.paint.bounds + by,
                content_mask: at.clip,
                ..self.paint
            },
            ..*self
        }
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.tiles().len()
    }

    pub fn append_to(
        &self,
        paints: &mut Vec<PathPaint>,
        curves: &mut Vec<PathCurve>,
        tiles: &mut Vec<PathTile>,
    ) {
        let paint_index = paints.len() as u32;
        let curve_start = curves.len() as u32;
        paints.push(self.paint);
        curves.extend(self.tiles.curves().iter().map(|curve| PathCurve {
            p0: curve.p0 + self.moved,
            p1: curve.p1 + self.moved,
            ..*curve
        }));
        tiles.extend(self.tiles.tiles().iter().map(|tile| PathTile {
            paint: paint_index,
            curve_start: curve_start + tile.curve_start,
            top_left: tile.top_left + self.moved,
            bottom_right: tile.bottom_right + self.moved,
            reference: tile.reference + self.moved,
            curves_top_left: tile.curves_top_left + self.moved,
            curves_bottom_right: tile.curves_bottom_right + self.moved,
            ..*tile
        }));
    }
}

impl From<PaintedPath> for Primitive {
    fn from(path: PaintedPath) -> Self {
        Primitive::Path(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{point, size};

    fn square(x: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(0.)),
            size: size(ScaledPixels(10.), ScaledPixels(10.)),
        }
    }

    fn quad(x: f32) -> Quad {
        Quad {
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            ..Default::default()
        }
    }

    fn underline(x: f32) -> Underline {
        Underline {
            order: 0,
            pad: 0,
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            color: Hsla::default(),
            thickness: ScaledPixels(1.),
            wavy: false.into(),
            transformation: TransformationMatrix::unit(),
        }
    }

    #[test]
    fn what_is_painted_turned_is_turned_the_same_where_a_scroll_takes_it() {
        let place = |x: f32, y: f32| point(ScaledPixels(x), ScaledPixels(y));
        let turned = |centre| TransformationMatrix::about(centre, [3., -2.], 0.5, 0.15);
        let moved = turned(place(40., 60.)).moved(place(7., -25.));
        let there = turned(place(47., 35.));
        assert_eq!(moved.rotation_scale, there.rotation_scale);
        for (moved, there) in moved.translation.into_iter().zip(there.translation) {
            assert!((moved - there).abs() < 0.001, "{moved}, not {there}");
        }
    }

    fn sight() -> ContentMask<ScaledPixels> {
        let size = size(ScaledPixels(100.), ScaledPixels(10.));
        let bounds = Bounds::new(Point::default(), size);
        ContentMask { bounds }
    }

    fn unclipped(x: f32) -> Quad {
        let content_mask = ContentMask {
            bounds: sight().bounds.dilate(ScaledPixels(1000.)),
        };
        Quad {
            content_mask,
            ..quad(x)
        }
    }

    fn view(scene: &mut Scene, paint: impl FnOnce(&mut Scene)) -> Placed {
        scene.begin_painting(Some(sight()));
        paint(scene);
        scene.end_painting()
    }

    fn scrolled(placed: &Placed, by: f32) -> Placed {
        placed.scrolled_to(point(ScaledPixels(by), ScaledPixels(0.)), Some(sight()))
    }

    fn shows(scene: &mut Scene) -> Vec<[f32; 2]> {
        scene.finish();
        let mut shown = Vec::new();
        for quad in &scene.quads {
            let bounds = quad.bounds.intersect(&quad.content_mask.bounds);
            shown.push([bounds.left().0, bounds.right().0]);
        }
        shown
    }

    #[test]
    fn a_part_painted_alone_stands_where_scrolls_have_what_is_around_it() {
        let mut part = Placed::default();
        let row = view(&mut Scene::default(), |scene| {
            scene.insert_primitive(unclipped(50.));
            part = view(scene, |scene| scene.insert_primitive(unclipped(70.)));
        });
        let mut scene = Scene::default();
        let row = scrolled(&row, -55.);
        scene.place(row.clone());
        assert_eq!(shows(&mut scene), [[0., 5.], [15., 25.]]);

        let mut alone = Scene::default();
        alone.insert_primitive(unclipped(17.));
        let changed = scene.graft(slice::from_ref(&row), &part, &mut alone);
        let changed = changed.expect("the box that shows other than it did");
        assert_eq!([changed.left().0, changed.right().0], [15., 27.]);
        assert_eq!(shows(&mut scene), [[0., 5.], [17., 27.]]);

        scene.clear();
        scene.place(scrolled(&row, -40.));
        assert_eq!(shows(&mut scene), [[10., 20.], [32., 42.]]);

        scene.clear();
        view(&mut scene, |scene| scene.place(scrolled(&part, 15.)));
        assert_eq!(shows(&mut scene), [[32., 42.]]);
    }

    #[test]
    fn what_a_part_painted_out_of_sight_shows_once_a_scroll_brings_it() {
        let mut part = Placed::default();
        let row = view(&mut Scene::default(), |scene| {
            scene.begin_painting(None);
            scene.insert_primitive(unclipped(20.));
            part = scene.end_painting();
        });
        let mut scene = Scene::default();
        scene.place(row.clone());
        let mut alone = Scene::default();
        alone.insert_primitive(unclipped(-30.));
        let changed = scene.graft(slice::from_ref(&row), &part, &mut alone);
        let changed = changed.expect("the box that shows other than it did");
        assert_eq!([changed.left().0, changed.right().0], [20., 30.]);
        assert_eq!(shows(&mut scene), [[0.; 2]; 0]);

        scene.clear();
        scene.place(scrolled(&row, 50.));
        let parts = scene.parts(&[square(20.)]);
        assert_eq!(parts.scene.quads.len(), 1);
    }

    #[test]
    fn a_part_with_a_native_view_has_the_whole_window_shown() {
        let native_view = PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id: HitboxId::placeholder(),
            bounds: square(0.),
            content_mask: sight(),
            background: Hsla::default(),
        };
        let mut scene = Scene::default();
        let part = view(&mut scene, |scene| scene.insert_primitive(native_view));
        let mut alone = Scene::default();
        alone.insert_primitive(unclipped(0.));
        assert!(scene.graft(&[], &part, &mut alone).is_none());
        let mut alone = Scene::default();
        alone.insert_primitive(unclipped(5.));
        assert!(scene.graft(&[], &part, &mut alone).is_some());
    }

    fn batch_labels(scene: &mut Scene) -> Vec<String> {
        scene.finish();
        scene.batches().map(|batch| batch.label()).collect()
    }

    #[test]
    fn a_native_view_in_a_layer_is_covered_by_what_the_layer_paints_after_it() {
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(quad(0.));
        scene.insert_primitive(PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id: HitboxId::placeholder(),
            bounds: square(0.),
            content_mask: ContentMask { bounds: square(0.) },
            background: Hsla::default(),
        });
        scene.insert_primitive(quad(0.));
        // A quad beside the view shares nothing with it, so it isn't held back.
        scene.insert_primitive(quad(20.));
        scene.pop_layer();
        assert_eq!(
            batch_labels(&mut scene),
            ["quads (1)", "native views (1)", "quads (2)"]
        );
    }

    fn native_view(hitbox_id: HitboxId, x: f32) -> PaintNativeView {
        PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id,
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            background: Hsla::default(),
        }
    }

    #[test]
    fn a_native_view_painted_twice_is_kept_where_it_was_painted_first() {
        let first_hitbox = HitboxId::placeholder();
        let second_hitbox = first_hitbox.next();
        let mut scene = Scene::default();
        // The quad can't be drawn with the underline it covers, so the first
        // occurrence, painted over both, is drawn after the second, which
        // overlaps nothing.
        scene.insert_primitive(underline(0.));
        scene.insert_primitive(quad(0.));
        scene.insert_primitive(native_view(first_hitbox, 0.));
        scene.insert_primitive(native_view(second_hitbox, 20.));
        scene.finish();

        let shown = scene
            .native_views
            .iter()
            .map(|native_view| native_view.bounds)
            .collect::<Vec<_>>();
        assert_eq!(shown, [square(0.)]);
    }

    #[test]
    fn each_part_shows_what_lies_in_it_of_a_native_view_where_that_was_painted_first() {
        let first_hitbox = HitboxId::placeholder();
        let second_hitbox = first_hitbox.next();
        let mut scene = Scene::default();
        scene.insert_primitive(native_view(first_hitbox, 0.));
        scene.insert_primitive(native_view(second_hitbox, 20.));
        let half = |x: f32| Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(0.)),
            size: size(ScaledPixels(5.), ScaledPixels(10.)),
        };
        let shows = |regions: &[Bounds<ScaledPixels>]| {
            let parts = scene.parts(regions);
            let native_views = parts.scene.native_views.iter();
            native_views
                .map(|native_view| (native_view.hitbox_id, native_view.content_mask.bounds))
                .collect::<Vec<_>>()
        };
        let laid = |x: f32, y: f32| half(x) + point(ScaledPixels(0.), ScaledPixels(y));
        assert_eq!(
            shows(&[square(20.), half(0.), half(5.)]),
            [(first_hitbox, laid(0., 10.)), (first_hitbox, laid(0., 20.)),]
        );
        assert!(shows(&[square(20.)]).is_empty());
    }

    #[test]
    fn layers_are_drawn_in_paint_order() {
        // A quad painted after a layer goes above it.
        let mut scene = Scene::default();
        scene.insert_primitive(quad(0.));
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.insert_primitive(underline(5.));
        scene.pop_layer();
        scene.insert_primitive(quad(5.));
        assert_eq!(
            batch_labels(&mut scene),
            ["quads (1)", "underlines (2)", "quads (1)"]
        );

        // A layer goes above the layer painted before it.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.pop_layer();
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (1)", "quads (1)"]);
    }

    #[test]
    fn what_a_layer_paints_after_a_view_in_it_covers_the_view() {
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        view(&mut scene, |scene| scene.insert_primitive(quad(0.)));
        scene.insert_primitive(underline(5.));
        scene.pop_layer();
        assert_eq!(
            batch_labels(&mut scene),
            ["underlines (1)", "quads (1)", "underlines (1)"]
        );
    }

    #[test]
    fn a_layer_shows_what_the_box_around_its_view_leaves_of_it() {
        let row = view(&mut Scene::default(), |scene| {
            scene.push_layer();
            scene.insert_primitive(unclipped(50.));
            scene.insert_primitive(unclipped(70.));
            scene.pop_layer();
        });
        let mut scene = Scene::default();
        scene.place(scrolled(&row, -65.));
        assert_eq!(shows(&mut scene), [[5., 15.]]);
        let parts = scene.parts(&[square(10.)]);
        let shown = parts.scene.quads.iter().map(|quad| {
            let bounds = quad.bounds.intersect(&quad.content_mask.bounds);
            [bounds.left().0, bounds.right().0]
        });
        assert_eq!(shown.collect::<Vec<_>>(), [[0., 5.]]);
    }

    #[test]
    fn nested_layers_are_drawn_above_their_parents() {
        // A layer has one draw order, so what it paints after a nested layer
        // still goes below that layer.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        scene.insert_primitive(underline(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (2)", "quads (1)"]);

        // The same holds when the nested layer shares its parent's order.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(quad(0.));
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        scene.insert_primitive(quad(8.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["quads (3)"]);
        assert_eq!(
            scene
                .quads
                .iter()
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>(),
            [square(0.), square(8.), square(5.)]
        );

        // A layer goes above the layers nested in the layer before it.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.pop_layer();
        scene.pop_layer();
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (1)", "quads (1)"]);
    }
}
