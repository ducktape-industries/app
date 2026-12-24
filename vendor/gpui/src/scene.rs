// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, Edges, HitboxId, Hsla,
    NativeViewId, Path, PathTiles, Pixels, Point, Radians, ScaledPixels, Size, TimedTransformation,
    bounds_tree::BoundsTree, point, radians, size,
};
use smallvec::SmallVec;
use std::{
    collections::VecDeque, fmt::Debug, iter::Peekable, num::NonZeroU32, ops::Range, rc::Rc, slice,
    time::Duration,
};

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

struct Layer {
    primitives: SmallVec<[Range<usize>; 1]>,
    bounds: Bounds<ScaledPixels>,
    max_kind: PrimitiveKind,
    max_shared_kind: PrimitiveKind,
    /// Whether a native view was painted in the layer, which then can't be
    /// drawn as one: what was painted after the view has to cover it.
    has_native_view: bool,
}

#[derive(Default)]
#[expect(missing_docs)]
pub struct Scene {
    pub(crate) paint_operations: Vec<PaintOperation>,
    primitive_bounds: BoundsTree,
    layer_stack: Vec<usize>,
    layers: VecDeque<Layer>,
    pub shadows: Vec<Shadow>,
    pub quads: Vec<Quad>,
    pub paths: Vec<PaintedPath>,
    pub underlines: Vec<Underline>,
    pub monochrome_sprites: Vec<MonochromeSprite>,
    pub subpixel_sprites: Vec<SubpixelSprite>,
    pub polychrome_sprites: Vec<PolychromeSprite>,
    pub surfaces: Vec<PaintSurface>,
    pub native_views: Vec<PaintNativeView>,
    animations: Vec<SpriteAnimation>,
    clock: Duration,
    motions: Vec<Playing>,
    /// The motion that what is painted now goes under.
    under: Option<usize>,
    moving: Vec<Moving>,
    /// The box around all that was painted since a view last set it, what was clipped away too.
    pub(crate) reach: Bounds<ScaledPixels>,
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

/// How often a scene shows what it plays, however fast the display. A mark it plays stands for as
/// long as what it tells of, and showing it is the whole window drawn again.
const SHOWN_A_SECOND: u128 = 30;

/// How long until a scene next shows what moves smoothly: the moments are the clock's own, so many
/// marks are shown moving in the same frame.
fn until_shown(clock: Duration) -> Duration {
    let (now, second) = (clock.as_nanos(), Duration::from_secs(1).as_nanos());
    let next = now * SHOWN_A_SECOND / second + 1;
    let until = (second * next).div_ceil(SHOWN_A_SECOND) - now;
    Duration::from_nanos(until as u64)
}

/// How a [`PaintMotion`] goes through its round. A round in steps moves only from one step to the
/// next: the pose is asked at the step's place among them (the third of four at 0.5), and the
/// window sleeps while it stands.
#[derive(Clone)]
pub enum MotionRound {
    /// Moving each time the scene shows what it plays, this long.
    Smooth(Duration),
    /// This long, in so many equal steps.
    Even(Duration, NonZeroU32),
    /// In steps something else keeps: brought to a clock, it says how long it stands if time ends it.
    Kept(Rc<dyn Fn(Duration) -> Option<Duration>>),
}

impl MotionRound {
    fn at(&self, clock: Duration, delay: Duration) -> (f64, Option<Duration>) {
        let (lasts, steps) = match self {
            Self::Smooth(lasts) => (lasts, None),
            Self::Even(lasts, steps) => (lasts, Some(u128::from(steps.get()))),
            Self::Kept(go_to) => return (0., go_to(clock)),
        };
        let lasts = lasts.as_nanos().max(1);
        let into = (clock.as_nanos() + lasts - delay.as_nanos() % lasts) % lasts;
        let Some(steps) = steps else {
            return (into as f64 / lasts as f64, Some(until_shown(clock)));
        };
        let step = into * steps / lasts;
        let until = (lasts * (step + 1)).div_ceil(steps);
        let rests = Duration::from_nanos((until - into) as u64);
        (step as f64 / steps as f64, Some(rests))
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
    /// Where it stands at a time of [`crate::App::motion_clock`].
    pub fn at(&self, clock: Duration) -> PaintPose {
        let (round, _) = self.round.at(clock, self.delay);
        (self.pose)(round as f32)
    }

    /// How long it stays where it stands at `clock`, and nothing when time alone does not move it on.
    fn rests_for(&self, clock: Duration) -> Option<Duration> {
        let (_, rests) = self.round.at(clock, self.delay);
        rests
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
    /// The motion it is painted under.
    parent: Option<usize>,
    /// Whether anything it paints was kept.
    holds: bool,
}

struct Moving {
    painted: Primitive,
    under: usize,
    at: usize,
    /// Whether an animation of its own changed it since it was last posed.
    turned: bool,
}

#[expect(missing_docs)]
impl Scene {
    pub fn clear(&mut self) {
        self.paint_operations.clear();
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.layers.clear();
        self.paths.clear();
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.subpixel_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
        self.native_views.clear();
        self.animations.clear();
        self.motions.clear();
        self.under = None;
        self.moving.clear();
        self.reach = Bounds::default();
    }

    pub(crate) fn set_clock(&mut self, clock: Duration) {
        self.clock = clock;
    }

    pub(crate) fn clock(&self) -> Duration {
        self.clock
    }

    pub(crate) fn push_motion(&mut self, motion: SceneMotion) {
        self.motions.push(Playing {
            pose: motion.at(self.clock),
            motion: motion.clone(),
            parent: self.under,
            holds: false,
        });
        self.under = Some(self.motions.len() - 1);
        self.paint_operations
            .push(PaintOperation::StartMotion(motion));
    }

    pub(crate) fn pop_motion(&mut self) {
        self.under = self.under.and_then(|under| self.motions[under].parent);
        self.paint_operations.push(PaintOperation::EndMotion);
    }

    pub(crate) fn paints_under_motion(&self) -> bool {
        self.under.is_some()
    }

    /// Inserts a sprite that [`Self::advance_animations`] keeps moving. The
    /// sprite's color is taken as its color before the animation's alpha.
    pub(crate) fn insert_animated_sprite(
        &mut self,
        mut sprite: MonochromeSprite,
        mut animation: SpriteAnimation,
    ) {
        sprite.animation = SpriteAnimationId(self.animations.len() as u32);
        animation.base_color = sprite.color;
        self.animations.push(animation);
        if !self.try_insert_primitive(sprite.into()) {
            self.animations.pop();
        }
    }

    /// How long the window may wait between presents of this scene while only
    /// its animations need a frame: `None` when nothing in it animates, and
    /// zero when an animation wants every frame.
    pub(crate) fn animation_frame_interval(&self) -> Option<Duration> {
        self.animations
            .iter()
            .map(|animation| {
                animation
                    .transformation
                    .min_frame_interval()
                    .unwrap_or_default()
            })
            .min()
    }

    /// How long until something it plays is next shown moving, and `None` when time alone moves
    /// nothing it plays.
    pub(crate) fn next_step(&self) -> Option<Duration> {
        self.playing()
            .filter_map(|motion| motion.rests_for(self.clock))
            .min()
    }

    fn playing(&self) -> impl Iterator<Item = &PaintMotion> {
        self.motions
            .iter()
            .filter(|playing| playing.holds)
            .map(|playing| &playing.motion.motion)
    }

    /// Moves every animated sprite, and what every motion holds, to its pose at `clock` on the
    /// app's synced animation clock, without the scene being rebuilt; false when nothing moved.
    pub(crate) fn advance_animations(&mut self, clock: Duration) -> bool {
        self.clock = clock;
        let mut shows = false;
        for animation in &self.animations {
            let painted = match animation.moving {
                Some(moving) => match self.moving.get_mut(moving) {
                    Some(Moving {
                        painted: Primitive::MonochromeSprite(sprite),
                        turned,
                        ..
                    }) => Some((sprite, Some(turned))),
                    _ => None,
                },
                None => self
                    .monochrome_sprites
                    .get_mut(animation.sprite_index)
                    .map(|sprite| (sprite, None)),
            };
            let Some((sprite, turned)) = painted else {
                continue;
            };
            let (transformation, color) = animation.at(clock);
            if (sprite.transformation, sprite.color) == (transformation, color) {
                continue;
            }
            (sprite.transformation, sprite.color) = (transformation, color);
            match turned {
                Some(turned) => *turned = true,
                None => shows = true,
            }
        }

        let mut moved = SmallVec::<[bool; 8]>::new();
        for playing in &mut self.motions {
            let pose = playing.motion.at(clock);
            let carried = playing.parent.is_some_and(|parent| moved[parent]);
            moved.push(carried || pose != playing.pose);
            playing.pose = pose;
        }
        for moving in &mut self.moving {
            if !moved[moving.under] && !moving.turned {
                continue;
            }
            shows = true;
            moving.turned = false;
            let at = moving.at;
            match posed(&moving.painted, moving.under, &self.motions) {
                Primitive::Shadow(shadow) => self.shadows[at] = shadow,
                Primitive::Quad(quad) => self.quads[at] = quad,
                Primitive::Path(path) => self.paths[at] = path,
                Primitive::Underline(underline) => self.underlines[at] = underline,
                Primitive::MonochromeSprite(sprite) => self.monochrome_sprites[at] = sprite,
                Primitive::SubpixelSprite(sprite) => self.subpixel_sprites[at] = sprite,
                Primitive::PolychromeSprite(sprite) => self.polychrome_sprites[at] = sprite,
                Primitive::Surface(_) | Primitive::NativeView(_) => {}
            }
        }
        shows
    }

    /// The box `primitive` stays in: where it is painted, or wherever the motions it is
    /// `under` may take it.
    fn painted_within(&self, primitive: &Primitive, under: Option<usize>) -> Bounds<ScaledPixels> {
        let (within, clip) = self.reached_and_clip(primitive, under);
        within.intersect(&clip)
    }

    /// The box a primitive is painted in at every moment of the motions it is under, and the one
    /// that is shown of it.
    fn reached_and_clip(
        &self,
        primitive: &Primitive,
        under: Option<usize>,
    ) -> (Bounds<ScaledPixels>, Bounds<ScaledPixels>) {
        carriers(under, &self.motions).fold(
            (primitive.painted_bounds(), primitive.content_mask().bounds),
            |(within, _), carrier| {
                let SceneMotion { motion, clip, .. } = &carrier.motion;
                (within.union(&motion.within), clip.bounds)
            },
        )
    }

    pub fn len(&self) -> usize {
        self.paint_operations.len()
    }

    pub fn push_layer(&mut self) {
        self.layer_stack.push(self.layers.len());
        self.layers.push_back(Layer {
            primitives: SmallVec::new(),
            bounds: Bounds::default(),
            max_kind: PrimitiveKind::Shadow,
            max_shared_kind: PrimitiveKind::NativeView,
            has_native_view: false,
        });
        self.paint_operations.push(PaintOperation::StartLayer);
    }

    pub fn pop_layer(&mut self) {
        self.layer_stack.pop();
        if self.layer_stack.is_empty() {
            while let Some(layer) = self.layers.pop_front() {
                self.insert_layer(layer);
            }
        }
        self.paint_operations.push(PaintOperation::EndLayer);
    }

    fn insert_layer(&mut self, layer: Layer) {
        if layer.primitives.is_empty() {
            return;
        }
        if layer.has_native_view {
            self.insert_layer_around_native_views(layer);
            return;
        }
        let order =
            self.primitive_bounds
                .insert(layer.bounds, layer.max_kind, layer.max_shared_kind);
        for index in layer.primitives.into_iter().flatten() {
            if let PaintOperation::Primitive(primitive, under) = &self.paint_operations[index] {
                let (primitive, under) = (primitive.clone(), *under);
                self.push_primitive(primitive, under, order);
            }
        }
    }

    /// Inserts a layer that a native view was painted in.
    ///
    /// A layer's primitives share one place in the drawing order, where they
    /// are drawn by kind and not in the order they were painted. A native
    /// view erases what is drawn before it, so the layer is inserted in parts:
    /// what was painted before each view, the view, and what was painted after.
    fn insert_layer_around_native_views(&mut self, layer: Layer) {
        let mut part = Vec::new();
        for index in layer.primitives.into_iter().flatten() {
            let PaintOperation::Primitive(primitive, under) = &self.paint_operations[index] else {
                continue;
            };
            let painted = (primitive.clone(), *under);
            if primitive.kind() == PrimitiveKind::NativeView {
                self.insert_layer_part(std::mem::take(&mut part));
                self.insert_layer_part(vec![painted]);
            } else {
                part.push(painted);
            }
        }
        self.insert_layer_part(part);
    }

    fn insert_layer_part(&mut self, primitives: Vec<(Primitive, Option<usize>)>) {
        let Some((first, under)) = primitives.first() else {
            return;
        };
        let mut bounds = self.painted_within(first, *under);
        let mut max_kind = PrimitiveKind::Shadow;
        let mut max_shared_kind = PrimitiveKind::NativeView;
        for (primitive, under) in &primitives {
            let kind = primitive.kind();
            bounds = bounds.join(&self.painted_within(primitive, *under));
            max_kind = max_kind.max(kind);
            max_shared_kind = max_shared_kind.min(kind.max_shared_kind());
        }
        let order = self
            .primitive_bounds
            .insert(bounds, max_kind, max_shared_kind);
        for (primitive, under) in primitives {
            self.push_primitive(primitive, under, order);
        }
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        self.try_insert_primitive(primitive.into());
    }

    /// Returns whether the primitive was kept, rather than clipped away.
    fn try_insert_primitive(&mut self, primitive: Primitive) -> bool {
        let (reached, clip) = self.reached_and_clip(&primitive, self.under);
        self.reach = self.reach.join(&reached);
        let clipped_bounds = reached.intersect(&clip);
        if clipped_bounds.is_empty() {
            return false;
        }

        let kind = primitive.kind();
        if let Some(&layer) = self.layer_stack.last()
            && let Some(layer) = self.layers.get_mut(layer)
        {
            layer.bounds = layer.bounds.join(&clipped_bounds);
            layer.max_kind = layer.max_kind.max(kind);
            layer.max_shared_kind = layer.max_shared_kind.min(kind.max_shared_kind());
            layer.has_native_view |= kind == PrimitiveKind::NativeView;
            let index = self.paint_operations.len();
            match layer.primitives.last_mut() {
                Some(range) if range.end == index => range.end += 1,
                _ => layer.primitives.push(index..index + 1),
            }
        } else {
            let order = self
                .primitive_bounds
                .insert(clipped_bounds, kind, kind.max_shared_kind());
            self.push_primitive(primitive.clone(), self.under, order);
        }
        self.paint_operations
            .push(PaintOperation::Primitive(primitive, self.under));
        true
    }

    fn push_primitive(&mut self, mut primitive: Primitive, under: Option<usize>, order: DrawOrder) {
        *primitive.order_mut() = order;
        let shown = match under {
            Some(under) => posed(&primitive, under, &self.motions),
            None => primitive.clone(),
        };
        let at = match shown {
            Primitive::Shadow(shadow) => pushed(&mut self.shadows, shadow),
            Primitive::Quad(quad) => pushed(&mut self.quads, quad),
            Primitive::Path(path) => pushed(&mut self.paths, path),
            Primitive::Underline(underline) => pushed(&mut self.underlines, underline),
            Primitive::MonochromeSprite(sprite) => pushed(&mut self.monochrome_sprites, sprite),
            Primitive::SubpixelSprite(sprite) => pushed(&mut self.subpixel_sprites, sprite),
            Primitive::PolychromeSprite(sprite) => pushed(&mut self.polychrome_sprites, sprite),
            Primitive::Surface(surface) => return self.surfaces.push(surface),
            Primitive::NativeView(native_view) => return self.native_views.push(native_view),
        };
        let Some(under) = under else {
            return;
        };
        if let Primitive::MonochromeSprite(sprite) = &primitive
            && let Some(animation) = self.animations.get_mut(sprite.animation.0 as usize)
        {
            animation.moving = Some(self.moving.len());
        }
        self.moving.push(Moving {
            painted: primitive,
            under,
            at,
            turned: false,
        });
        let mut holder = Some(under);
        while let Some(playing) = holder.map(|holder| &mut self.motions[holder])
            && !playing.holds
        {
            playing.holds = true;
            holder = playing.parent;
        }
    }

    pub fn replay(&mut self, range: Range<usize>, prev_scene: &Scene) {
        for operation in &prev_scene.paint_operations[range] {
            match operation {
                PaintOperation::Primitive(primitive, _) => {
                    // Animation ids index the scene they were inserted into.
                    if let Primitive::MonochromeSprite(sprite) = primitive
                        && let Some(animation) =
                            prev_scene.animations.get(sprite.animation.0 as usize)
                    {
                        self.insert_animated_sprite(*sprite, *animation);
                    } else {
                        self.insert_primitive(primitive.clone());
                    }
                }
                PaintOperation::StartLayer => self.push_layer(),
                PaintOperation::EndLayer => self.pop_layer(),
                PaintOperation::StartMotion(motion) => self.push_motion(motion.clone()),
                PaintOperation::EndMotion => self.pop_motion(),
            }
        }
    }

    pub fn finish(&mut self) {
        debug_assert!(self.layer_stack.is_empty(), "unbalanced scene layers");
        let mut moving: [Vec<&mut usize>; PRIMITIVE_KINDS] = Default::default();
        for held in &mut self.moving {
            moving[held.painted.kind() as usize].push(&mut held.at);
        }
        let [
            shadows,
            quads,
            paths,
            underlines,
            monochrome_sprites,
            subpixel_sprites,
            polychrome_sprites,
            ..,
        ] = moving;
        let keys = &mut Vec::new();
        sort_followed(&mut self.shadows, shadows, keys, |shadow| (shadow.order, 0));
        sort_followed(&mut self.quads, quads, keys, |quad| (quad.order, 0));
        follow(&self.paths, paths, |path| path.order);
        self.paths.sort_by_key(|path| path.order);
        sort_followed(&mut self.underlines, underlines, keys, |underline| {
            (underline.order, 0)
        });
        sort_followed(
            &mut self.monochrome_sprites,
            monochrome_sprites,
            keys,
            |sprite| (sprite.order, sprite.tile.texture_id.index),
        );
        sort_followed(
            &mut self.subpixel_sprites,
            subpixel_sprites,
            keys,
            |sprite| (sprite.order, sprite.tile.texture_id.index),
        );
        sort_followed(
            &mut self.polychrome_sprites,
            polychrome_sprites,
            keys,
            |sprite| (sprite.order, sprite.tile.texture_id.index),
        );
        self.surfaces.sort_by_key(|surface| surface.order);
        self.native_views
            .sort_by_key(|native_view| native_view.order);
        self.keep_first_painted_native_views();

        // Sorting moved the sprites, so animations learn where theirs ended up.
        if !self.animations.is_empty() {
            for (index, sprite) in self.monochrome_sprites.iter().enumerate() {
                if let Some(animation) = self.animations.get_mut(sprite.animation.0 as usize) {
                    animation.sprite_index = index;
                }
            }
        }
    }

    /// Drops every occurrence of a native view but the one painted first,
    /// because a platform view can only be in one place.
    ///
    /// That is the occurrence whose hitbox takes the view's mouse input. It
    /// isn't always the first in the drawing order, which depends on what each
    /// occurrence overlaps.
    fn keep_first_painted_native_views(&mut self) {
        let native_views = &self.native_views;
        let is_repeated = native_views.iter().enumerate().any(|(index, native_view)| {
            native_views[..index]
                .iter()
                .any(|earlier| earlier.id == native_view.id)
        });
        if !is_repeated {
            return;
        }
        let mut first_painted: Vec<(NativeViewId, HitboxId)> = Vec::new();
        for operation in &self.paint_operations {
            if let PaintOperation::Primitive(Primitive::NativeView(native_view), _) = operation
                && !first_painted.iter().any(|(id, _)| *id == native_view.id)
            {
                first_painted.push((native_view.id, native_view.hitbox_id));
            }
        }
        self.native_views
            .retain(|native_view| first_painted.contains(&(native_view.id, native_view.hitbox_id)));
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

fn pushed<T>(held: &mut Vec<T>, primitive: T) -> usize {
    held.push(primitive);
    held.len() - 1
}

/// The motions it is `under`, the innermost first.
fn carriers(under: Option<usize>, playing: &[Playing]) -> impl Iterator<Item = &Playing> {
    std::iter::successors(under.map(|under| &playing[under]), |carrier| {
        carrier.parent.map(|parent| &playing[parent])
    })
}

fn posed(painted: &Primitive, under: usize, playing: &[Playing]) -> Primitive {
    carriers(Some(under), playing).fold(painted.clone(), Primitive::posed)
}

/// Moves each index of `followed` to where sorting `primitives` by `key` will put the primitive
/// it names.
fn follow<T, K: Ord>(primitives: &[T], followed: Vec<&mut usize>, key: impl Fn(&T) -> K) {
    if followed.is_empty() {
        return;
    }
    let mut order: Vec<usize> = (0..primitives.len()).collect();
    order.sort_by_key(|at| key(&primitives[*at]));
    let mut landed = vec![0; primitives.len()];
    for (to, from) in order.into_iter().enumerate() {
        landed[from] = to;
    }
    for at in followed {
        *at = landed[*at];
    }
}

fn sort_followed<T: Copy>(
    primitives: &mut [T],
    followed: Vec<&mut usize>,
    keys: &mut Vec<(u64, u32)>,
    key: impl Fn(&T) -> (u32, u32),
) {
    follow(primitives, followed, &key);
    sort_in_place(primitives, keys, key);
}

/// Sorts small `(key, index)` pairs instead of the primitives themselves, then moves each
/// primitive into place once. Primitives are large, so a comparison sort that shuffles them
/// directly spends most of its time copying. Ties keep insertion order, as `sort_by_key`
/// does, because the index is part of what is sorted.
fn sort_in_place<T: Copy>(
    primitives: &mut [T],
    keys: &mut Vec<(u64, u32)>,
    key: impl Fn(&T) -> (u32, u32),
) {
    if primitives.is_sorted_by_key(&key) {
        return;
    }
    keys.clear();
    keys.extend(primitives.iter().enumerate().map(|(index, primitive)| {
        let (major, minor) = key(primitive);
        ((major as u64) << 32 | minor as u64, index as u32)
    }));
    keys.sort_unstable();

    // `keys[target].1` is the source index for `target`. Follow each cycle of that
    // permutation, marking visited slots by pointing them at themselves.
    for start in 0..primitives.len() {
        if keys[start].1 as usize == start {
            continue;
        }
        let displaced = primitives[start];
        let mut target = start;
        loop {
            let source = keys[target].1 as usize;
            keys[target].1 = target as u32;
            if source == start {
                primitives[target] = displaced;
                break;
            }
            primitives[target] = primitives[source];
            target = source;
        }
    }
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

const PRIMITIVE_KINDS: usize = PrimitiveKind::NativeView as usize + 1;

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

pub(crate) enum PaintOperation {
    /// What was painted, and which of the scene's motions it was painted under.
    Primitive(Primitive, Option<usize>),
    StartLayer,
    EndLayer,
    StartMotion(SceneMotion),
    EndMotion,
}

#[derive(Clone)]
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
            Primitive::NativeView(native_view) => &mut native_view.order,
        }
    }

    /// The primitive as a motion has it, behind the clip the motion moves behind; a surface or a
    /// native view stays where it is.
    fn posed(self, Playing { motion, pose, .. }: &Playing) -> Self {
        let over = pose.transformation;
        let painted = self.content_mask().bounds;
        let clipped = |bounds: Bounds<ScaledPixels>| ContentMask {
            bounds: bounds.intersect(&motion.clip.bounds),
        };
        let content_mask = clipped(over.transform_bounds(painted));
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
            Primitive::Path(path) => Primitive::Path(path.posed(pose, content_mask)),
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
            Primitive::Surface(surface) => Primitive::Surface(PaintSurface {
                content_mask: clipped(painted),
                ..surface
            }),
            Primitive::NativeView(native_view) => Primitive::NativeView(PaintNativeView {
                content_mask: clipped(painted),
                ..native_view
            }),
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
    pub animation: SpriteAnimationId,
    pub tile: AtlasTile,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub transformation: TransformationMatrix,
}

/// Refers to an animation of the scene a sprite is inserted into.
///
/// A single `u32` so it fits the sprite's existing padding and leaves the
/// instance layout unchanged on every backend; renderers ignore it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct SpriteAnimationId(u32);

impl SpriteAnimationId {
    /// No animation.
    pub const NONE: Self = Self(u32::MAX);
}

impl Default for SpriteAnimationId {
    fn default() -> Self {
        Self::NONE
    }
}

/// A [`TimedTransformation`] the window applies to a sprite right before
/// every present, so the scene can be presented again without being redrawn.
#[derive(Copy, Clone, Debug)]
pub(crate) struct SpriteAnimation {
    transformation: TimedTransformation,
    center: Point<Pixels>,
    scale_factor: f32,
    /// The transformation it is painted through.
    through: TransformationMatrix,
    base_color: Hsla,
    sprite_index: usize,
    /// Where the scene keeps the sprite as it was painted, when a motion moves it too.
    moving: Option<usize>,
}

impl SpriteAnimation {
    pub(crate) fn new(
        transformation: TimedTransformation,
        center: Point<Pixels>,
        scale_factor: f32,
        through: TransformationMatrix,
    ) -> Self {
        Self {
            transformation,
            center,
            scale_factor,
            through,
            base_color: Hsla::default(),
            sprite_index: usize::MAX,
            moving: None,
        }
    }

    fn at(&self, clock: Duration) -> (TransformationMatrix, Hsla) {
        let pose = self.transformation.at(clock);
        let matrix = pose.into_matrix(self.center, self.scale_factor);
        (
            self.through.compose(matrix),
            self.base_color.opacity(pose.alpha_factor()),
        )
    }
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
    tiles: Rc<PathTiles>,
    paint: PathPaint,
    path: Path,
    scale_factor: f32,
    transformation: TransformationMatrix,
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
            tiles: Rc::new(tiles),
            paint,
            path,
            scale_factor,
            transformation,
        }
    }

    fn posed(self, pose: &PaintPose, content_mask: ContentMask<ScaledPixels>) -> Self {
        let color = pose.shown_background(self.paint.color);
        let transformation = pose.transformation.compose(self.transformation);
        Self {
            order: self.order,
            ..Self::through(
                self.path,
                self.scale_factor,
                transformation,
                content_mask,
                color,
            )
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
        curves.extend_from_slice(self.tiles.curves());
        tiles.extend(self.tiles.tiles().iter().map(|tile| PathTile {
            paint: paint_index,
            curve_start: curve_start + tile.curve_start,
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

    #[test]
    fn a_native_view_painted_twice_is_kept_where_it_was_painted_first() {
        let native_view = |hitbox_id: HitboxId, x: f32| PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id,
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            background: Hsla::default(),
        };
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
