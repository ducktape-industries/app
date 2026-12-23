// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, Edges, Hsla, Pixels,
    Point, Radians, ScaledPixels, Size, bounds_tree::BoundsTree, point, radians, size,
};
use smallvec::SmallVec;
use std::{
    fmt::Debug,
    iter::Peekable,
    num::NonZeroU32,
    ops::{Add, Range, Sub},
    rc::Rc,
    slice,
    sync::Arc,
    time::Duration,
};

#[allow(non_camel_case_types, unused)]
#[expect(missing_docs)]
pub type PathVertex_ScaledPixels = PathVertex<ScaledPixels>;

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

#[derive(Default)]
#[expect(missing_docs)]
pub struct Scene {
    pub(crate) paint_operations: Vec<PaintOperation>,
    primitive_bounds: BoundsTree<ScaledPixels>,
    layer_stack: Vec<DrawOrder>,
    pub shadows: Vec<Shadow>,
    pub quads: Vec<Quad>,
    pub paths: Vec<Path<ScaledPixels>>,
    pub underlines: Vec<Underline>,
    pub monochrome_sprites: Vec<MonochromeSprite>,
    pub subpixel_sprites: Vec<SubpixelSprite>,
    pub polychrome_sprites: Vec<PolychromeSprite>,
    pub surfaces: Vec<PaintSurface>,
    clock: Duration,
    motions: Vec<Playing>,
    motion_stack: Vec<usize>,
    moving: Vec<Moving>,
}

/// Where a [`PaintMotion`] has what is painted under it, at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintPose {
    /// Applied over where it was painted, in scaled pixels about the window's origin.
    pub transformation: TransformationMatrix,
    /// Multiplies what it was painted with.
    pub opacity: f32,
    /// What it paints in the first of each pair is shown in the second.
    pub colors: SmallVec<[(Hsla, Hsla); 1]>,
    /// What a picture it paints shows in place of the frame it was painted with.
    pub tile: Option<AtlasTile>,
}

impl PaintPose {
    /// Moved by `by`, and scaled and turned (in full turns) about `centre`.
    pub fn about(centre: Point<ScaledPixels>, [x, y]: [f32; 2], scale: f32, turns: f32) -> Self {
        let back = point(ScaledPixels(-centre.x.0), ScaledPixels(-centre.y.0));
        Self {
            transformation: TransformationMatrix::unit()
                .translate(centre + point(ScaledPixels(x), ScaledPixels(y)))
                .rotate(radians(turns * std::f32::consts::TAU))
                .scale(size(scale, scale))
                .translate(back),
            opacity: 1.,
            colors: SmallVec::new(),
            tile: None,
        }
    }

    fn shown(&self, painted: Hsla) -> Hsla {
        let same = |(from, _): &&(Hsla, Hsla)| {
            (from.h, from.s, from.l) == (painted.h, painted.s, painted.l) && from.a > 0.
        };
        let shown = match self.colors.iter().find(same) {
            Some((from, to)) => Hsla {
                a: to.a * painted.a / from.a,
                ..*to
            },
            None => painted,
        };
        shown.opacity(self.opacity)
    }

    fn shown_background(&self, painted: Background) -> Background {
        match painted.as_solid() {
            Some(solid) => self.shown(solid).into(),
            None => painted.opacity(self.opacity),
        }
    }
}

/// How a [`PaintMotion`] goes through its round. A round in steps moves only from one step to the
/// next: the pose is asked at the step's place among them (the third of four at 0.5), and the
/// window sleeps while it stands.
#[derive(Clone, Debug)]
pub enum MotionRound {
    /// Moving on every frame, this long.
    Smooth(Duration),
    /// This long, in so many equal steps.
    Even(Duration, NonZeroU32),
    /// In steps that each stand until their time from the round's start; the last ends it.
    Until(Arc<[Duration]>),
}

struct Step {
    at: u128,
    of: u128,
    until: u128,
}

impl MotionRound {
    fn lasts(&self) -> u128 {
        let lasts = match self {
            Self::Smooth(lasts) | Self::Even(lasts, _) => *lasts,
            Self::Until(ends) => ends.last().copied().unwrap_or_default(),
        };
        lasts.as_nanos().max(1)
    }

    fn step(&self, into: u128) -> Option<Step> {
        match self {
            Self::Smooth(_) => None,
            Self::Even(_, steps) => {
                let of = u128::from(steps.get());
                let at = into * of / self.lasts();
                Some(Step {
                    at,
                    of,
                    until: (self.lasts() * (at + 1)).div_ceil(of),
                })
            }
            Self::Until(ends) => {
                let at = ends.partition_point(|end| end.as_nanos() <= into);
                let until = ends.get(at).map(|end| end.as_nanos());
                Some(Step {
                    at: at as u128,
                    of: ends.len().max(1) as u128,
                    until: until.unwrap_or(self.lasts()),
                })
            }
        }
    }

    /// Which step stands so long after a round began.
    pub(crate) fn step_at(&self, since: Duration) -> usize {
        let step = self.step(since.as_nanos() % self.lasts());
        step.map_or(0, |step| step.at as usize)
    }
}

/// A looping movement of what is painted under it ([`crate::Window::with_motion`]): the scene
/// plays it on its own, so no view renders and nothing is laid out as it goes.
#[derive(Clone)]
pub struct PaintMotion {
    /// One round of it.
    pub round: MotionRound,
    /// How far into the round the shared clock's start is held back.
    pub delay: Duration,
    /// Played under Reduce Motion too, as a caret is: it says something, and moves nothing.
    pub essential: bool,
    /// Where it stands, from 0 to 1 through the round.
    pub pose: Rc<dyn Fn(f32) -> PaintPose>,
    /// A box holding everything it paints, wherever it stands.
    pub within: Bounds<ScaledPixels>,
}

impl PaintMotion {
    fn into_round(&self, clock: Duration) -> u128 {
        let lasts = self.round.lasts();
        (clock.as_nanos() + lasts - self.delay.as_nanos() % lasts) % lasts
    }

    /// Where it stands at a time of [`crate::App::motion_clock`].
    pub fn at(&self, clock: Duration) -> PaintPose {
        let into = self.into_round(clock);
        let round = match self.round.step(into) {
            None => into as f64 / self.round.lasts() as f64,
            Some(step) => step.at as f64 / step.of as f64,
        };
        (self.pose)(round as f32)
    }

    /// How long it stays where it stands at `clock`; no time at all when it moves on every frame.
    fn rests_for(&self, clock: Duration) -> Duration {
        let into = self.into_round(clock);
        let step = self.round.step(into);
        Duration::from_nanos(step.map_or(0, |step| step.until - into) as u64)
    }
}

/// A [`PaintMotion`] as a scene plays it.
#[derive(Clone)]
pub(crate) struct SceneMotion {
    pub(crate) motion: PaintMotion,
    /// The transformation it was painted through.
    pub(crate) through: TransformationMatrix,
    /// The clip it moves behind.
    pub(crate) clip: ContentMask<ScaledPixels>,
}

impl SceneMotion {
    fn at(&self, clock: Duration) -> PaintPose {
        let mut pose = self.motion.at(clock);
        pose.transformation = self
            .through
            .compose(pose.transformation)
            .compose(self.through.inverse());
        pose
    }
}

struct Playing {
    motion: SceneMotion,
    pose: PaintPose,
}

struct Moving {
    painted: Primitive,
    motions: SmallVec<[usize; 1]>,
    at: usize,
}

#[expect(missing_docs)]
impl Scene {
    pub fn clear(&mut self) {
        self.paint_operations.clear();
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.paths.clear();
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.subpixel_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
        self.motions.clear();
        self.motion_stack.clear();
        self.moving.clear();
    }

    pub(crate) fn set_clock(&mut self, clock: Duration) {
        self.clock = clock;
    }

    pub(crate) fn clock(&self) -> Duration {
        self.clock
    }

    /// How long until something it plays moves: no time at all while one moves on every frame,
    /// and nothing when it plays nothing.
    pub(crate) fn rests_for(&self) -> Option<Duration> {
        let playing = self.moving.iter().flat_map(|moving| &moving.motions);
        playing
            .map(|motion| self.motions[*motion].motion.motion.rests_for(self.clock))
            .min()
    }

    pub(crate) fn push_motion(&mut self, motion: SceneMotion) {
        self.motion_stack.push(self.motions.len());
        self.motions.push(Playing {
            pose: motion.at(self.clock),
            motion: motion.clone(),
        });
        self.paint_operations
            .push(PaintOperation::StartMotion(motion));
    }

    pub(crate) fn pop_motion(&mut self) {
        self.motion_stack.pop();
        self.paint_operations.push(PaintOperation::EndMotion);
    }

    /// Moves what a motion holds to where it stands at `clock`; false when nothing moved.
    pub(crate) fn advance(&mut self, clock: Duration) -> bool {
        self.clock = clock;
        let mut moved = SmallVec::<[bool; 8]>::new();
        for playing in &mut self.motions {
            let pose = playing.motion.at(clock);
            moved.push(pose != playing.pose);
            playing.pose = pose;
        }
        let mut shows = false;
        for moving in &self.moving {
            if !moving.motions.iter().any(|motion| moved[*motion]) {
                continue;
            }
            shows = true;
            let at = moving.at;
            match posed(&moving.painted, &moving.motions, &self.motions) {
                Primitive::Shadow(shadow) => self.shadows[at] = shadow,
                Primitive::Quad(quad) => self.quads[at] = quad,
                Primitive::Path(path) => self.paths[at] = path,
                Primitive::Underline(underline) => self.underlines[at] = underline,
                Primitive::MonochromeSprite(sprite) => self.monochrome_sprites[at] = sprite,
                Primitive::SubpixelSprite(sprite) => self.subpixel_sprites[at] = sprite,
                Primitive::PolychromeSprite(sprite) => self.polychrome_sprites[at] = sprite,
                Primitive::Surface(_) => {}
            }
        }
        shows
    }

    fn painted_within(&self, primitive: &Primitive) -> Bounds<ScaledPixels> {
        let Some(outermost) = self.motion_stack.first() else {
            return primitive
                .painted_bounds()
                .intersect(&primitive.content_mask().bounds);
        };
        self.motion_stack
            .iter()
            .map(|motion| self.motions[*motion].motion.motion.within)
            .fold(primitive.painted_bounds(), |within, inner| {
                within.union(&inner)
            })
            .intersect(&self.motions[*outermost].motion.clip.bounds)
    }

    pub fn len(&self) -> usize {
        self.paint_operations.len()
    }

    pub fn push_layer(&mut self, bounds: Bounds<ScaledPixels>) {
        let order = self.primitive_bounds.insert(bounds);
        self.layer_stack.push(order);
        self.paint_operations
            .push(PaintOperation::StartLayer(bounds));
    }

    pub fn pop_layer(&mut self) {
        self.layer_stack.pop();
        self.paint_operations.push(PaintOperation::EndLayer);
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        let mut primitive = primitive.into();
        let clipped_bounds = self.painted_within(&primitive);

        if clipped_bounds.is_empty() {
            return;
        }

        let order = self
            .layer_stack
            .last()
            .copied()
            .unwrap_or_else(|| self.primitive_bounds.insert(clipped_bounds));
        *primitive.order_mut() = order;
        if let Primitive::Path(path) = &mut primitive {
            path.id = PathId(self.paths.len());
        }
        let shown = match self.motion_stack.is_empty() {
            true => primitive.clone(),
            false => posed(&primitive, &self.motion_stack, &self.motions),
        };
        let at = match shown {
            Primitive::Shadow(shadow) => pushed(&mut self.shadows, shadow),
            Primitive::Quad(quad) => pushed(&mut self.quads, quad),
            Primitive::Path(path) => pushed(&mut self.paths, path),
            Primitive::Underline(underline) => pushed(&mut self.underlines, underline),
            Primitive::MonochromeSprite(sprite) => pushed(&mut self.monochrome_sprites, sprite),
            Primitive::SubpixelSprite(sprite) => pushed(&mut self.subpixel_sprites, sprite),
            Primitive::PolychromeSprite(sprite) => pushed(&mut self.polychrome_sprites, sprite),
            Primitive::Surface(surface) => pushed(&mut self.surfaces, surface),
        };
        if !self.motion_stack.is_empty() {
            self.moving.push(Moving {
                painted: primitive.clone(),
                motions: SmallVec::from_slice(&self.motion_stack),
                at,
            });
        }
        self.paint_operations
            .push(PaintOperation::Primitive(primitive));
    }

    pub fn replay(&mut self, range: Range<usize>, prev_scene: &Scene) {
        for operation in &prev_scene.paint_operations[range] {
            match operation {
                PaintOperation::Primitive(primitive) => self.insert_primitive(primitive.clone()),
                PaintOperation::StartLayer(bounds) => self.push_layer(*bounds),
                PaintOperation::EndLayer => self.pop_layer(),
                PaintOperation::StartMotion(motion) => self.push_motion(motion.clone()),
                PaintOperation::EndMotion => self.pop_motion(),
            }
        }
    }

    pub fn finish(&mut self) {
        let mut moving: [SmallVec<[&mut usize; 8]>; PRIMITIVE_KINDS] = Default::default();
        for held in &mut self.moving {
            moving[held.painted.kind() as usize].push(&mut held.at);
        }
        let [
            shadows,
            quads,
            paths,
            underlines,
            monochrome,
            subpixel,
            polychrome,
            surfaces,
        ] = moving;
        sort_following(&mut self.shadows, shadows, |shadow| shadow.order);
        sort_following(&mut self.quads, quads, |quad| quad.order);
        sort_following(&mut self.paths, paths, |path| path.order);
        sort_following(&mut self.underlines, underlines, |underline| {
            underline.order
        });
        sort_following(&mut self.monochrome_sprites, monochrome, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_following(&mut self.subpixel_sprites, subpixel, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_following(&mut self.polychrome_sprites, polychrome, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_following(&mut self.surfaces, surfaces, |surface| surface.order);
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
        }
    }
}

fn pushed<T>(held: &mut Vec<T>, primitive: T) -> usize {
    held.push(primitive);
    held.len() - 1
}

/// Sorts `held` by `key`, in place order where equal, and moves each index of `followed` with
/// the primitive it names.
fn sort_following<T, K: Ord>(
    held: &mut [T],
    followed: SmallVec<[&mut usize; 8]>,
    key: impl Fn(&T) -> K,
) {
    if !followed.is_empty() {
        let mut order: Vec<usize> = (0..held.len()).collect();
        order.sort_by_key(|at| key(&held[*at]));
        let mut landed = vec![0; held.len()];
        for (to, from) in order.into_iter().enumerate() {
            landed[from] = to;
        }
        for at in followed {
            *at = landed[*at];
        }
    }
    held.sort_by_key(key);
}

fn posed(painted: &Primitive, motions: &[usize], playing: &[Playing]) -> Primitive {
    motions.iter().rev().fold(painted.clone(), |primitive, at| {
        let Playing { motion, pose } = &playing[*at];
        let mask = pose
            .transformation
            .bounds_of(primitive.content_mask().bounds);
        let mask = ContentMask {
            bounds: mask.intersect(&motion.clip.bounds),
        };
        primitive.posed(pose, mask)
    })
}

const PRIMITIVE_KINDS: usize = PrimitiveKind::Surface as usize + 1;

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
}

pub(crate) enum PaintOperation {
    Primitive(Primitive),
    StartLayer(Bounds<ScaledPixels>),
    EndLayer,
    StartMotion(SceneMotion),
    EndMotion,
}

#[derive(Clone)]
#[expect(missing_docs)]
pub enum Primitive {
    Shadow(Shadow),
    Quad(Quad),
    Path(Path<ScaledPixels>),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    SubpixelSprite(SubpixelSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
}

#[expect(missing_docs)]
impl Primitive {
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
        }
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::SubpixelSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
        }
    }

    fn kind(&self) -> PrimitiveKind {
        match self {
            Primitive::Shadow(_) => PrimitiveKind::Shadow,
            Primitive::Quad(_) => PrimitiveKind::Quad,
            Primitive::Path(_) => PrimitiveKind::Path,
            Primitive::Underline(_) => PrimitiveKind::Underline,
            Primitive::MonochromeSprite(_) => PrimitiveKind::MonochromeSprite,
            Primitive::SubpixelSprite(_) => PrimitiveKind::SubpixelSprite,
            Primitive::PolychromeSprite(_) => PrimitiveKind::PolychromeSprite,
            Primitive::Surface(_) => PrimitiveKind::Surface,
        }
    }

    fn order_mut(&mut self) -> &mut DrawOrder {
        match self {
            Primitive::Shadow(shadow) => &mut shadow.order,
            Primitive::Quad(quad) => &mut quad.order,
            Primitive::Path(path) => &mut path.order,
            Primitive::Underline(underline) => &mut underline.order,
            Primitive::MonochromeSprite(sprite) => &mut sprite.order,
            Primitive::SubpixelSprite(sprite) => &mut sprite.order,
            Primitive::PolychromeSprite(sprite) => &mut sprite.order,
            Primitive::Surface(surface) => &mut surface.order,
        }
    }

    /// The primitive as `pose` has it, clipped to `content_mask`; a surface stays where it is.
    fn posed(self, pose: &PaintPose, content_mask: ContentMask<ScaledPixels>) -> Self {
        let over = pose.transformation;
        match self {
            Primitive::Shadow(shadow) => Primitive::Shadow(Shadow {
                transformation: over.compose(shadow.transformation),
                color: pose.shown(shadow.color),
                content_mask,
                ..shadow
            }),
            Primitive::Quad(quad) => Primitive::Quad(Quad {
                transformation: over.compose(quad.transformation),
                background: pose.shown_background(quad.background),
                border_color: pose.shown(quad.border_color),
                content_mask,
                ..quad
            }),
            Primitive::Path(path) => {
                let mut path = path.transformed(over, content_mask);
                path.color = pose.shown_background(path.color);
                Primitive::Path(path)
            }
            Primitive::Underline(underline) => Primitive::Underline(Underline {
                transformation: over.compose(underline.transformation),
                color: pose.shown(underline.color),
                content_mask,
                ..underline
            }),
            Primitive::MonochromeSprite(sprite) => Primitive::MonochromeSprite(MonochromeSprite {
                transformation: over.compose(sprite.transformation),
                color: pose.shown(sprite.color),
                content_mask,
                ..sprite
            }),
            Primitive::SubpixelSprite(sprite) => Primitive::SubpixelSprite(SubpixelSprite {
                transformation: over.compose(sprite.transformation),
                color: pose.shown(sprite.color),
                content_mask,
                ..sprite
            }),
            Primitive::PolychromeSprite(sprite) => Primitive::PolychromeSprite(PolychromeSprite {
                transformation: over.compose(sprite.transformation),
                opacity: sprite.opacity * pose.opacity,
                tile: pose.tile.unwrap_or(sprite.tile),
                content_mask,
                ..sprite
            }),
            Primitive::Surface(surface) => Primitive::Surface(surface),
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
            Primitive::Path(_) | Primitive::Surface(_) => return *self.bounds(),
        };
        transformation.bounds_of(*self.bounds())
    }
}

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
    paths_iter: Peekable<slice::Iter<'a, Path<ScaledPixels>>>,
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
            (self.paths_iter.peek().map(|q| q.order), PrimitiveKind::Path),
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
    pub pad: [u32; 2],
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
    pub element_bounds: Bounds<ScaledPixels>,
    pub element_corner_radii: Corners<ScaledPixels>,
    /// 0 = drop shadow (rendered outside the element), 1 = inset shadow (rendered inside).
    pub inset: u32,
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
    /// The unit matrix, has no effect.
    pub fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    /// Move the origin by a given point
    pub fn translate(mut self, point: Point<ScaledPixels>) -> Self {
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

    /// The smallest box holding `bounds` once transformed.
    pub fn bounds_of(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        if *self == Self::unit() {
            return bounds;
        }
        let corners = [
            bounds.origin,
            bounds.top_right(),
            bounds.bottom_left(),
            bounds.bottom_right(),
        ]
        .map(|corner| self.map(corner));
        let (mut left, mut top) = (f32::MAX, f32::MAX);
        let (mut right, mut bottom) = (f32::MIN, f32::MIN);
        for corner in corners {
            left = left.min(corner.x.0);
            right = right.max(corner.x.0);
            top = top.min(corner.y.0);
            bottom = bottom.max(corner.y.0);
        }
        Bounds::from_corners(
            point(ScaledPixels(left), ScaledPixels(top)),
            point(ScaledPixels(right), ScaledPixels(bottom)),
        )
    }

    fn map(&self, at: Point<ScaledPixels>) -> Point<ScaledPixels> {
        let [[a, b], [c, d]] = self.rotation_scale;
        let [x, y] = self.translation;
        point(
            ScaledPixels(a * at.x.0 + b * at.y.0 + x),
            ScaledPixels(c * at.x.0 + d * at.y.0 + y),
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
    pub pad: u32,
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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs)]
pub struct PathId(pub usize);

/// A line made up of a series of vertices and control points.
#[derive(Clone, Debug)]
#[expect(missing_docs)]
pub struct Path<P: Clone + Debug + Default + PartialEq> {
    pub id: PathId,
    pub order: DrawOrder,
    pub bounds: Bounds<P>,
    pub content_mask: ContentMask<P>,
    pub vertices: Vec<PathVertex<P>>,
    pub color: Background,
    start: Point<P>,
    current: Point<P>,
    contour_count: usize,
}

impl Path<Pixels> {
    /// Create a new path with the given starting point.
    pub fn new(start: Point<Pixels>) -> Self {
        Self {
            id: PathId(0),
            order: DrawOrder::default(),
            vertices: Vec::new(),
            start,
            current: start,
            bounds: Bounds {
                origin: start,
                size: Default::default(),
            },
            content_mask: Default::default(),
            color: Default::default(),
            contour_count: 0,
        }
    }

    /// Scale this path by the given factor.
    pub fn scale(&self, factor: f32) -> Path<ScaledPixels> {
        Path {
            id: self.id,
            order: self.order,
            bounds: self.bounds.scale(factor),
            content_mask: self.content_mask.scale(factor),
            vertices: self
                .vertices
                .iter()
                .map(|vertex| vertex.scale(factor))
                .collect(),
            start: self.start.map(|start| start.scale(factor)),
            current: self.current.scale(factor),
            contour_count: self.contour_count,
            color: self.color,
        }
    }

    /// Move the start, current point to the given point.
    pub fn move_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        self.start = to;
        self.current = to;
    }

    /// Draw a straight line from the current point to the given point.
    pub fn line_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }
        self.current = to;
    }

    /// Draw a curve from the current point to the given point, using the given control point.
    pub fn curve_to(&mut self, to: Point<Pixels>, ctrl: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }

        self.push_triangle(
            (self.current, ctrl, to),
            (point(0., 0.), point(0.5, 0.), point(1., 1.)),
        );
        self.current = to;
    }

    /// Push a triangle to the Path.
    pub fn push_triangle(
        &mut self,
        xy: (Point<Pixels>, Point<Pixels>, Point<Pixels>),
        st: (Point<f32>, Point<f32>, Point<f32>),
    ) {
        self.bounds = self
            .bounds
            .union(&Bounds {
                origin: xy.0,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.1,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.2,
                size: Default::default(),
            });

        self.vertices.push(PathVertex {
            xy_position: xy.0,
            st_position: st.0,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.1,
            st_position: st.1,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.2,
            st_position: st.2,
            content_mask: Default::default(),
        });
    }
}

impl Path<ScaledPixels> {
    /// This path as `transformation` draws it, clipped by `content_mask` on screen.
    pub fn transformed(
        mut self,
        transformation: TransformationMatrix,
        content_mask: ContentMask<ScaledPixels>,
    ) -> Self {
        for vertex in &mut self.vertices {
            vertex.xy_position = transformation.map(vertex.xy_position);
        }
        self.bounds = transformation.bounds_of(self.bounds);
        self.content_mask = content_mask;
        self
    }
}

impl<T> Path<T>
where
    T: Clone + Debug + Default + PartialEq + PartialOrd + Add<T, Output = T> + Sub<Output = T>,
{
    #[allow(unused)]
    #[expect(missing_docs)]
    pub fn clipped_bounds(&self) -> Bounds<T> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
}

impl From<Path<ScaledPixels>> for Primitive {
    fn from(path: Path<ScaledPixels>) -> Self {
        Primitive::Path(path)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathVertex<P: Clone + Debug + Default + PartialEq> {
    pub xy_position: Point<P>,
    pub st_position: Point<f32>,
    pub content_mask: ContentMask<P>,
}

#[expect(missing_docs)]
impl PathVertex<Pixels> {
    pub fn scale(&self, factor: f32) -> PathVertex<ScaledPixels> {
        PathVertex {
            xy_position: self.xy_position.scale(factor),
            st_position: self.st_position,
            content_mask: self.content_mask.scale(factor),
        }
    }
}
