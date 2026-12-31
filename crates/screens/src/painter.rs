//! What the app's renderer has a graphics card do, done here a pixel at a time, so that a picture comes
//! out the same on a computer without one: the fragment half of `vendor/gpui-wgpu/src/shaders.wgsl`,
//! which `tests.rs` holds it to. Colours are mixed as the card mixes them, in sRGB.
use crate::atlas::Atlas;
use anyhow::Result;
use gpui::{
    AtlasTile, Background, BorderStyle, Bounds, Corners, DevicePixels, Hsla, PathCurve, PathPaint,
    PathTile, PlatformAtlas, PlatformHeadlessRenderer, PrimitiveBatch, Quad, Rgba, ScaledPixels,
    Scene, Shadow, Size, TransformationMatrix, Underline, get_gamma_correction_ratios,
};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{f32::consts::PI, sync::Arc};

type Vec2 = [f32; 2];
type Color = [f32; 4];

const GAMMA: f32 = 1.8;

#[derive(Default)]
pub struct Painter {
    atlas: Arc<Atlas>,
}

impl PlatformHeadlessRenderer for Painter {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<RgbaImage> {
        let mut canvas = Canvas::new(size.width.0 as usize, size.height.0 as usize);
        let textures = self.atlas.textures();
        for batch in scene.batches() {
            match batch {
                PrimitiveBatch::Shadows(range) => {
                    scene.shadows[range]
                        .iter()
                        .for_each(|shadow| canvas.shadow(shadow));
                }
                PrimitiveBatch::Quads(range) => {
                    scene.quads[range].iter().for_each(|quad| canvas.quad(quad));
                }
                PrimitiveBatch::Paths(range) => {
                    let (mut paints, mut curves, mut tiles) = (vec![], vec![], vec![]);
                    for path in &scene.paths[range] {
                        path.append_to(&mut paints, &mut curves, &mut tiles);
                    }
                    let backgrounds: Vec<_> =
                        paints.iter().map(|paint| Fill::of(paint.color)).collect();
                    for tile in &tiles {
                        let paint = tile.paint as usize;
                        canvas.path_tile(tile, &paints[paint], &backgrounds[paint], &curves);
                    }
                }
                PrimitiveBatch::Underlines(range) => {
                    let underlines = &scene.underlines[range];
                    underlines
                        .iter()
                        .for_each(|underline| canvas.underline(underline));
                }
                PrimitiveBatch::MonochromeSprites { range, .. } => {
                    for sprite in &scene.monochrome_sprites[range] {
                        let place = Placed::new(
                            sprite.bounds,
                            sprite.content_mask.bounds,
                            sprite.transformation,
                        );
                        canvas.glyph(place, &sprite.tile, sprite.color, &textures);
                    }
                }
                PrimitiveBatch::SubpixelSprites { range, .. } => {
                    for sprite in &scene.subpixel_sprites[range] {
                        let place = Placed::new(
                            sprite.bounds,
                            sprite.content_mask.bounds,
                            sprite.transformation,
                        );
                        canvas.glyph(place, &sprite.tile, sprite.color, &textures);
                    }
                }
                PrimitiveBatch::PolychromeSprites { range, .. } => {
                    for sprite in &scene.polychrome_sprites[range] {
                        let Some(texture) = textures.of(&sprite.tile) else {
                            continue;
                        };
                        let place = Placed::new(
                            sprite.bounds,
                            sprite.content_mask.bounds,
                            sprite.transformation,
                        );
                        let bounds = place.own;
                        canvas.each(place, |at| {
                            let texel = in_tile(&sprite.tile, bounds, at);
                            let mut color = texture.sample(texel[0], texel[1]);
                            if sprite.grayscale.as_bool() {
                                let [red, green, blue, alpha] = color;
                                let gray = red * 0.2126 + green * 0.7152 + blue * 0.0722;
                                color = [gray, gray, gray, alpha];
                            }
                            let outside = bounds.distance(at, &sprite.corner_radii);
                            color[3] *= sprite.opacity * (0.5 - outside).clamp(0.0, 1.0);
                            color
                        });
                    }
                }
                PrimitiveBatch::Surfaces(_) | PrimitiveBatch::NativeViews(_) => {}
            }
        }
        Ok(canvas.finished())
    }

    fn render_scene(&mut self, _: &Scene, _: Size<DevicePixels>) -> Result<()> {
        Ok(())
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.atlas.clone()
    }
}

#[derive(Clone, Copy)]
struct Rect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Rect {
    fn of(bounds: Bounds<ScaledPixels>) -> Self {
        let (left, top) = (bounds.origin.x.0, bounds.origin.y.0);
        Self {
            left,
            top,
            right: left + bounds.size.width.0,
            bottom: top + bounds.size.height.0,
        }
    }

    fn size(self) -> Vec2 {
        [self.right - self.left, self.bottom - self.top]
    }

    fn off_centre(self, at: Vec2) -> Vec2 {
        [
            at[0] - (self.left + self.right) / 2.0,
            at[1] - (self.top + self.bottom) / 2.0,
        ]
    }

    fn holds(self, at: Vec2) -> bool {
        at[0] >= self.left && at[0] < self.right && at[1] >= self.top && at[1] < self.bottom
    }

    fn cut_to(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    /// How far outside the rounded rectangle a place is, negative inside it.
    fn distance(self, at: Vec2, radii: &Corners<ScaledPixels>) -> f32 {
        let from_centre = self.off_centre(at);
        let radius = nearest_radius(from_centre, radii);
        let size = self.size();
        rounded_distance(
            [
                from_centre[0].abs() - size[0] / 2.0 + radius,
                from_centre[1].abs() - size[1] / 2.0 + radius,
            ],
            radius,
        )
    }
}

fn nearest_radius(from_centre: Vec2, radii: &Corners<ScaledPixels>) -> f32 {
    match (from_centre[0] < 0.0, from_centre[1] < 0.0) {
        (true, true) => radii.top_left.0,
        (true, false) => radii.bottom_left.0,
        (false, true) => radii.top_right.0,
        (false, false) => radii.bottom_right.0,
    }
}

fn rounded_distance(from_corner_centre: Vec2, radius: f32) -> f32 {
    let [x, y] = from_corner_centre;
    if radius == 0.0 {
        return x.max(y);
    }
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
}

/// Where a primitive lands: its own rectangle, moved and turned by its transformation, seen through its mask.
struct Placed {
    own: Rect,
    covers: Rect,
    back: Option<[f32; 6]>,
}

impl Placed {
    fn new(
        bounds: Bounds<ScaledPixels>,
        mask: Bounds<ScaledPixels>,
        through: TransformationMatrix,
    ) -> Self {
        let (own, mask) = (Rect::of(bounds), Rect::of(mask));
        if through == TransformationMatrix::unit() {
            return Self {
                own,
                covers: own.cut_to(mask),
                back: None,
            };
        }
        let [[a, b], [c, d]] = through.rotation_scale;
        let [x, y] = through.translation;
        let whole = a * d - b * c;
        let undo = if whole == 0.0 { 0.0 } else { 1.0 / whole };
        Self {
            own,
            covers: Rect::of(through.transform_bounds(bounds)).cut_to(mask),
            back: Some([d * undo, -b * undo, -c * undo, a * undo, x, y]),
        }
    }

    fn local(&self, at: Vec2) -> Option<Vec2> {
        let Some([a, b, c, d, x, y]) = self.back else {
            return Some(at);
        };
        let from = [at[0] - x, at[1] - y];
        let local = [a * from[0] + b * from[1], c * from[0] + d * from[1]];
        self.own.holds(local).then_some(local)
    }
}

/// A `Background`'s parts, which gpui keeps to itself and writes only for its shaders and as JSON.
#[derive(Serialize, Deserialize)]
struct Parts {
    tag: String,
    color_space: String,
    solid: Hsla,
    gradient_angle_or_pattern_height: f32,
    colors: [Stop; 2],
}

#[derive(Serialize, Deserialize)]
struct Stop {
    color: Hsla,
    percentage: f32,
}

enum Fill {
    Solid(Color),
    Gradient {
        angle: f32,
        ends: [Color; 2],
        at: Vec2,
        oklab: bool,
    },
    Slashes {
        color: Color,
        width: f32,
        height: f32,
    },
    Checks {
        color: Color,
        side: f32,
    },
}

impl Fill {
    fn of(background: Background) -> Self {
        let written = serde_json::to_value(background).expect("a background is written as JSON");
        let parts: Parts = serde_json::from_value(written).expect("a background's parts");
        let (color, measure) = (rgba(parts.solid), parts.gradient_angle_or_pattern_height);
        match parts.tag.as_str() {
            "LinearGradient" => {
                let oklab = parts.color_space == "Oklab";
                let end = |stop: &Stop| {
                    let [red, green, blue, alpha] = rgba(stop.color);
                    let to = if oklab { to_oklab } else { to_srgb };
                    let [red, green, blue] = to([red, green, blue]);
                    [red, green, blue, alpha]
                };
                Self::Gradient {
                    angle: (measure % 360.0 - 90.0) * PI / 180.0,
                    ends: [end(&parts.colors[0]), end(&parts.colors[1])],
                    at: [parts.colors[0].percentage, parts.colors[1].percentage],
                    oklab,
                }
            }
            "PatternSlash" => {
                let width = measure / 65535.0 / 255.0;
                Self::Slashes {
                    color,
                    width,
                    height: width + measure % 65535.0 / 255.0,
                }
            }
            "Checkerboard" => Self::Checks {
                color,
                side: measure,
            },
            _ => Self::Solid(color),
        }
    }

    fn at(&self, at: Vec2, bounds: Rect) -> Color {
        match *self {
            Self::Solid(color) => color,
            Self::Gradient {
                angle,
                ends,
                at: [from, to],
                oklab,
            } => {
                let [width, height] = bounds.size();
                let mut direction = [angle.cos(), angle.sin()];
                if width > height {
                    direction[1] *= height / width;
                } else {
                    direction[0] *= width / height;
                }
                let lies = direction[0].abs() > direction[1].abs();
                let extent = if lies { width } else { height };
                let length = direction[0].hypot(direction[1]);
                let mut share = 0.0;
                if length != 0.0 && extent != 0.0 {
                    let [x, y] = bounds.off_centre(at);
                    let along = (x * direction[0] + y * direction[1]) / (length * extent) + 0.5;
                    share = if to == from {
                        f32::from(along >= from)
                    } else {
                        ((along - from) / (to - from)).clamp(0.0, 1.0)
                    };
                }
                let mixed: [f32; 4] =
                    std::array::from_fn(|c| ends[0][c] + (ends[1][c] - ends[0][c]) * share);
                let [one, two, three, alpha] = mixed;
                let back = if oklab { from_oklab } else { from_srgb };
                let [red, green, blue] = back([one, two, three]);
                let dither = dither(at);
                [
                    red + dither / 255.0,
                    green + dither / 255.0,
                    blue + dither / 255.0,
                    alpha + dither * 1.5 / 255.0,
                ]
            }
            Self::Slashes {
                color,
                width,
                height,
            } => {
                let slope = (PI / 4.0).sin();
                let period = height * slope;
                let along = ((at[0] - bounds.left + at[1] - bounds.top) * slope) % period;
                let away = along.min(period - along) - period * (width / height) / 2.0;
                faded(color, (0.5 - away).clamp(0.0, 1.0))
            }
            Self::Checks { color, side } => {
                let column = ((at[0] - bounds.left) / side).floor();
                let row = ((at[1] - bounds.top) / side).floor();
                faded(color, ((column + row) % 2.0).clamp(0.0, 1.0))
            }
        }
    }
}

struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
    ratios: [f32; 4],
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0.0; 3]; width * height],
            ratios: get_gamma_correction_ratios(GAMMA),
        }
    }

    fn finished(self) -> RgbaImage {
        let bytes = self.pixels.iter().flat_map(|pixel| {
            let [red, green, blue] = pixel.map(|part| (part * 255.0).round() as u8);
            [red, green, blue, 255]
        });
        RgbaImage::from_raw(self.width as u32, self.height as u32, bytes.collect())
            .expect("four bytes a pixel")
    }

    /// Lays `color` over each pixel whose centre the primitive covers, asked with that centre in its own frame.
    fn each(&mut self, place: Placed, color: impl Fn(Vec2) -> Color) {
        let covers = place.covers;
        let within = |from: f32, to: f32, most: usize| {
            let from = (from - 0.5).ceil().max(0.0) as usize;
            let to = ((to - 0.5).ceil().max(0.0) as usize).min(most);
            from..to.max(from)
        };
        for y in within(covers.top, covers.bottom, self.height) {
            for x in within(covers.left, covers.right, self.width) {
                let Some(at) = place.local([x as f32 + 0.5, y as f32 + 0.5]) else {
                    continue;
                };
                let [red, green, blue, alpha] = color(at);
                if alpha > 0.0 {
                    let alpha = alpha.min(1.0);
                    let below = &mut self.pixels[y * self.width + x];
                    for (below, above) in below.iter_mut().zip([red, green, blue]) {
                        *below = (above * alpha + *below * (1.0 - alpha)).clamp(0.0, 1.0);
                    }
                }
            }
        }
    }

    fn glyph(
        &mut self,
        place: Placed,
        tile: &AtlasTile,
        color: Hsla,
        textures: &crate::atlas::Textures,
    ) {
        let Some(texture) = textures.of(tile) else {
            return;
        };
        let color = rgba(color);
        let bounds = place.own;
        let brightness = color[0] * 0.30 + color[1] * 0.59 + color[2] * 0.11;
        let contrast = (4.0 * (0.75 - brightness)).clamp(0.0, 1.0);
        let [a, b, c, d] = self.ratios;
        self.each(place, |at| {
            let texel = in_tile(tile, bounds, at);
            let covered = texture.sample(texel[0], texel[1])[0];
            let covered = covered * (contrast + 1.0) / (covered * contrast + 1.0);
            let corrected = (a * brightness + b) * covered + (c * brightness + d);
            faded(color, covered + covered * (1.0 - covered) * corrected)
        });
    }

    fn shadow(&mut self, shadow: &Shadow) {
        let place = Placed::new(
            shadow.bounds,
            shadow.content_mask.bounds,
            shadow.transformation,
        );
        let (element, shape) = (place.own, Rect::of(shadow.shape_bounds));
        let color = rgba(shadow.color);
        let blur = Blur::of(shape, &shadow.shape_corner_radii, shadow.blur_radius.0);
        self.each(place, |at| {
            let mut covered = match &blur {
                None => 0.5 - shape.distance(at, &shadow.shape_corner_radii),
                Some(blur) => blur.at(shape.off_centre(at)),
            }
            .clamp(0.0, 1.0);
            if shadow.inset.as_bool() {
                let outside = element.distance(at, &shadow.corner_radii);
                covered = (1.0 - covered) * (0.5 - outside).clamp(0.0, 1.0);
            }
            faded(color, covered)
        });
    }

    fn quad(&mut self, quad: &Quad) {
        let place = Placed::new(quad.bounds, quad.content_mask.bounds, quad.transformation);
        let bounds = place.own;
        let fill = Fill::of(quad.background);
        let (radii, widths) = (&quad.corner_radii, &quad.border_widths);
        let borders = [widths.top.0, widths.right.0, widths.bottom.0, widths.left.0];
        let corners = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ];
        if borders.iter().all(|width| *width == 0.0) && corners.iter().all(|radius| radius.0 == 0.0)
        {
            return self.each(place, |at| fill.at(at, bounds));
        }
        let edge = rgba(quad.border_color);
        let size = bounds.size();
        self.each(place, |at| {
            let from_centre = bounds.off_centre(at);
            let radius = nearest_radius(from_centre, radii);
            let border = [
                if from_centre[0] < 0.0 {
                    borders[3]
                } else {
                    borders[1]
                },
                if from_centre[1] < 0.0 {
                    borders[0]
                } else {
                    borders[2]
                },
            ]
            .map(|width| if width == 0.0 { -0.5 } else { width });
            let corner: Vec2 =
                std::array::from_fn(|axis| from_centre[axis].abs() - size[axis] / 2.0);
            let from_corner = corner.map(|away| away + radius);
            let straight = [corner[0] + border[0], corner[1] + border[1]];
            let outside = rounded_distance(from_corner, radius);
            let inside = if from_corner[0] <= 0.0 || from_corner[1] <= 0.0 {
                -straight[0].max(straight[1])
            } else if straight[0] > 0.0 || straight[1] > 0.0 {
                -1.0
            } else if border[0] == border[1] {
                -(outside + border[0])
            } else {
                ellipse_distance(from_corner, border.map(|width| (radius - width).max(0.0)))
            };
            let mut color = fill.at(at, bounds);
            if inside.max(outside) < 0.5 {
                let dash = match quad.border_style {
                    BorderStyle::Solid => 1.0,
                    BorderStyle::Dashed => dash(at, bounds, quad, from_corner),
                };
                color = over(color, faded(edge, dash * (0.5 - inside).clamp(0.0, 1.0)));
            }
            faded(color, (0.5 - outside).clamp(0.0, 1.0))
        });
    }

    fn path_tile(&mut self, tile: &PathTile, paint: &PathPaint, fill: &Fill, curves: &[PathCurve]) {
        let corner = |at: gpui::Point<f32>| [at.x, at.y];
        let ([left, top], [right, bottom]) = (corner(tile.top_left), corner(tile.bottom_right));
        let own = Rect {
            left,
            top,
            right,
            bottom,
        };
        let covers = own.cut_to(Rect::of(paint.content_mask.bounds));
        let place = Placed {
            own,
            covers,
            back: None,
        };
        let start = tile.curve_start as usize;
        let curves = &curves[start..start + tile.curve_count as usize];
        let (bounds, reference) = (Rect::of(paint.bounds), corner(tile.reference));
        self.each(place, |at| {
            let mut winding = Winding {
                turns: [tile.backdrop as f32; 2],
                weight: [0.0; 2],
            };
            for curve in curves {
                if curve.p0.x.min(curve.p1.x) >= at[0] + 0.5 {
                    break;
                }
                if curve.p0.y < at[1] + 0.5 {
                    winding.cross(curve, at);
                    winding.correct(corner(curve.p0), curve.sign, reference, at);
                    winding.correct(corner(curve.p1), -curve.sign, reference, at);
                }
            }
            let covered = winding.covered(paint.even_odd.as_bool());
            if covered == 0.0 {
                return [0.0; 4];
            }
            faded(fill.at(at, bounds), covered)
        });
    }

    fn underline(&mut self, underline: &Underline) {
        let place = Placed::new(
            underline.bounds,
            underline.content_mask.bounds,
            underline.transformation,
        );
        let color = rgba(underline.color);
        let (own, thickness) = (place.own, underline.thickness.0);
        let height = own.size()[1];
        let is_wavy = underline.wavy.as_bool();
        self.each(place, |at| {
            if !is_wavy {
                return faded(color, color[3]);
            }
            let across = (at[0] - own.left) / height;
            let down = (at[1] - own.top) / height - 0.5;
            let frequency = PI * 2.0 * thickness / height;
            let amplitude = thickness * 0.8 / height;
            let slope = (across * frequency).cos() * amplitude * frequency;
            let away = (down - (across * frequency).sin() * amplitude) / slope.hypot(1.0) * height;
            faded(
                color,
                color[3] * (0.5 - (away.abs() - thickness / 2.0)).clamp(0.0, 1.0),
            )
        });
    }
}

/// How often a closed outline goes around a pixel, counted along a ray to its left and one upwards.
struct Winding {
    turns: Vec2,
    weight: Vec2,
}

impl Winding {
    fn cross(&mut self, curve: &PathCurve, at: Vec2) {
        let (p0, p1) = (curve.p0, curve.p1);
        let near = |away: f32| (1.0 - 2.0 * away.abs()).clamp(0.0, 1.0);
        if p0.y <= at[1] && at[1] < p1.y {
            if p0.x.max(p1.x) <= at[0] - 0.5 {
                self.turns[0] += curve.sign;
            } else {
                let t = root(curve.a.y, curve.b.y, p0.y - at[1], 1.0);
                let away = at[0] - ((curve.a.x * t + curve.b.x) * t + p0.x);
                self.turns[0] += curve.sign * (away + 0.5).clamp(0.0, 1.0);
                self.weight[0] = self.weight[0].max(near(away));
            }
        }
        if p0.x.min(p1.x) <= at[0] && at[0] < p0.x.max(p1.x) {
            let direction = if p1.x > p0.x { 1.0 } else { -1.0 };
            if p1.y <= at[1] - 0.5 {
                self.turns[1] -= curve.sign * direction;
            } else if p0.y < at[1] + 0.5 {
                let t = root(curve.a.x, curve.b.x, p0.x - at[0], direction);
                let away = at[1] - ((curve.a.y * t + curve.b.y) * t + p0.y);
                self.turns[1] -= curve.sign * direction * (away + 0.5).clamp(0.0, 1.0);
                self.weight[1] = self.weight[1].max(near(away));
            }
        }
    }

    fn correct(&mut self, end: Vec2, step: f32, reference: Vec2, at: Vec2) {
        if end[0] <= reference[0] {
            let above = |line: f32| f32::from(end[1] <= line);
            self.turns[0] -= step * (above(at[1]) - above(reference[1]));
        }
        if end[1] <= reference[1] && end[0] <= at[0] {
            self.turns[1] += step;
        }
    }

    fn covered(&self, even_odd: bool) -> f32 {
        let ([across, down], [one, other]) = (self.turns, self.weight);
        let weighed = (across * one + down * other).abs() / (one + other).max(1.0 / 65536.0);
        let covered = weighed.max(across.abs().min(down.abs()));
        if even_odd {
            return 1.0 - (1.0 - (covered * 0.5).fract() * 2.0).abs();
        }
        covered.clamp(0.0, 1.0)
    }
}

fn root(a: f32, b: f32, c: f32, direction: f32) -> f32 {
    let below = b + direction * (b * b - 4.0 * a * c).max(0.0).sqrt();
    if below == 0.0 {
        return 0.0;
    }
    (-2.0 * c / below).clamp(0.0, 1.0)
}

/// Raph Levien's blurred rounded rectangle, as the shader has it.
struct Blur {
    half: Vec2,
    sharpness: f32,
    short: f32,
    radii: Corners<ScaledPixels>,
    exponent: Corners<ScaledPixels>,
    scale: Corners<ScaledPixels>,
}

impl Blur {
    fn of(shape: Rect, radii: &Corners<ScaledPixels>, sigma: f32) -> Option<Self> {
        if sigma == 0.0 {
            return None;
        }
        let size = shape.size();
        let spread = (sigma * 2.0_f32.sqrt()).max(1e-6);
        let sharpness = 1.0 / spread;
        let short = size[0].min(size[1]);
        let grown = |radius: f32, by: f32| radius.hypot(by * spread).min(0.5 * short);
        let fall = |side: f32| (-(0.5 * sharpness * side).powi(2)).exp();
        let delta = 1.25 * spread * (fall(size[0]) - fall(size[1]));
        let fitted = [size[0] + delta.min(0.0), size[1] - delta.max(0.0)];
        let long = fitted[0].max(fitted[1]);
        let each = |of: &dyn Fn(f32) -> f32| Corners {
            top_left: of(radii.top_left.0).into(),
            top_right: of(radii.top_right.0).into(),
            bottom_right: of(radii.bottom_right.0).into(),
            bottom_left: of(radii.bottom_left.0).into(),
        };
        Some(Self {
            half: [fitted[0] / 2.0, fitted[1] / 2.0],
            sharpness,
            short,
            radii: each(&|radius| grown(radius, 2.0)),
            exponent: each(&|radius| 2.0 * grown(radius, 2.0) / grown(radius, 1.15)),
            scale: each(&|radius| 0.5 * erf(sharpness * 0.5 * (long - 0.5 * radius))),
        })
    }

    fn at(&self, from_centre: Vec2) -> f32 {
        let of = |values| nearest_radius(from_centre, values);
        let (radius, exponent) = (of(&self.radii), of(&self.exponent));
        let past: Vec2 =
            std::array::from_fn(|axis| from_centre[axis].abs() - (self.half[axis] - radius));
        let [x, y] = past.map(|away| away.max(0.0));
        let outside = if x > 0.0 && y > 0.0 {
            (x.powf(exponent) + y.powf(exponent)).powf(1.0 / exponent)
        } else {
            x + y
        };
        let away = outside + past[0].max(past[1]).min(0.0) - radius;
        let fall = |distance: f32| erf(self.sharpness * distance);
        of(&self.scale) * (fall(self.short + away) - fall(away))
    }
}

fn erf(of: f32) -> f32 {
    let x = of.clamp(-10.0, 10.0) * (2.0 / PI.sqrt());
    let square = x * x;
    let y = x + (0.24295 + (0.03395 + 0.0104 * square) * square) * (x * square);
    y / y.hypot(1.0)
}

fn ellipse_distance(from_centre: Vec2, radii: Vec2) -> f32 {
    let on_circle = [from_centre[0] / radii[0], from_centre[1] / radii[1]];
    (on_circle[0].hypot(on_circle[1]) - 1.0) * (radii[0] + radii[1]) * -0.5
}

/// How much of a dashed border's dash is at a place: two widths drawn, one left open, fitted to the side
/// or, around rounded corners, to the whole edge.
fn dash(at: Vec2, bounds: Rect, quad: &Quad, from_corner: Vec2) -> f32 {
    const DRAWN: f32 = 2.0 / 3.0;
    let widths = &quad.border_widths;
    let is_lying = from_corner[0] < from_corner[1];
    let [width, height] = bounds.size();
    let from = [at[0] - bounds.left, at[1] - bounds.top];
    let border = if is_lying {
        widths.top.0.max(widths.bottom.0)
    } else {
        widths.left.0.max(widths.right.0)
    };
    let speed = 1.0 / (3.0 * border);
    let radii = &quad.corner_radii;
    let rounded = [
        radii.top_left,
        radii.top_right,
        radii.bottom_right,
        radii.bottom_left,
    ]
    .iter()
    .any(|radius| radius.0 != 0.0);
    let [along, length] = if rounded {
        around(at, bounds, radii, from_corner)
    } else if is_lying {
        [from[0], width]
    } else {
        [from[1], height]
    };
    let t = along * speed;
    let most = length * speed - if rounded { 0.0 } else { DRAWN };
    let period = if most >= 1.0 {
        most / most.floor()
    } else if !rounded && most > DRAWN {
        most
    } else {
        return 1.0;
    };
    let centred = (t + period / 2.0 - DRAWN / 2.0).rem_euclid(period) - period / 2.0;
    (0.5 - (centred.abs() - DRAWN / 2.0) / speed).clamp(0.0, 1.0)
}

/// How far a place is along the edge of a rounded rectangle, clockwise from the end of its top left corner,
/// and how long that edge is.
fn around(at: Vec2, bounds: Rect, radii: &Corners<ScaledPixels>, from_corner: Vec2) -> Vec2 {
    let [width, height] = bounds.size();
    let from = [at[0] - bounds.left, at[1] - bounds.top];
    let from_centre = bounds.off_centre(at);
    let [tl, tr, br, bl] = [
        radii.top_left.0,
        radii.top_right.0,
        radii.bottom_right.0,
        radii.bottom_left.0,
    ];
    let turn = |radius: f32| radius * PI / 2.0;
    let right = width - tl - tr + turn(tr);
    let bottom_right = right + height - tr - br;
    let bottom_left = bottom_right + turn(br) + width - br - bl;
    let left = bottom_left + turn(bl);
    let top_left = left + height - bl - tl;
    let whole = top_left + turn(tl);
    let is_corner = from_corner[0] >= 0.0 && from_corner[1] >= 0.0;
    let turned = |radius: f32| from_corner[1].atan2(from_corner[0]) * radius;
    let is_lying = from_corner[0] < from_corner[1];
    let along = match (is_corner, from_centre[0] < 0.0, from_centre[1] < 0.0) {
        (true, false, true) => right - turned(tr),
        (true, false, false) => bottom_right + turned(br),
        (true, true, false) => left - turned(bl),
        (true, true, true) => top_left + turned(tl),
        (false, _, true) if is_lying => from[0] - tl,
        (false, _, false) if is_lying => bottom_left - (from[0] - bl),
        (false, true, _) => top_left - (from[1] - tl),
        (false, false, _) => right + from[1] - tr,
    };
    [along, whole]
}

fn in_tile(tile: &AtlasTile, bounds: Rect, at: Vec2) -> Vec2 {
    let [width, height] = bounds.size();
    let (origin, size) = (tile.bounds.origin, tile.bounds.size);
    [
        origin.x.0 as f32 + (at[0] - bounds.left) / width * size.width.0 as f32,
        origin.y.0 as f32 + (at[1] - bounds.top) / height * size.height.0 as f32,
    ]
}

fn rgba(color: Hsla) -> Color {
    let Rgba { r, g, b, a } = color.into();
    [r, g, b, a]
}

fn faded([red, green, blue, alpha]: Color, by: f32) -> Color {
    [red, green, blue, alpha * by]
}

fn over(below: Color, above: Color) -> Color {
    let left = below[3] * (1.0 - above[3]);
    let alpha = above[3] + left;
    if alpha == 0.0 {
        return [0.0; 4];
    }
    let mixed = |channel: usize| (above[channel] * above[3] + below[channel] * left) / alpha;
    [mixed(0), mixed(1), mixed(2), alpha]
}

/// Ordered dither, from -1 to 1, which hides the bands of a gradient.
fn dither(at: Vec2) -> f32 {
    let (x, y) = (at[0] as u32 & 3, at[1] as u32 & 3);
    let z = x ^ y;
    let threshold = (z & 1) << 3 | (y & 1) << 2 | (z & 2) | (y & 2) >> 1;
    (threshold as f32 + 0.5) / 8.0 - 1.0
}

fn to_srgb(color: [f32; 3]) -> [f32; 3] {
    color.map(|part| match part < 0.0031308 {
        true => part * 12.92,
        false => 1.055 * part.powf(1.0 / 2.4) - 0.055,
    })
}

fn from_srgb(color: [f32; 3]) -> [f32; 3] {
    color.map(|part| match part < 0.04045 {
        true => part / 12.92,
        false => ((part + 0.055) / 1.055).powf(2.4),
    })
}

fn to_oklab([red, green, blue]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
    let m = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
    let s = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([light, a, b]: [f32; 3]) -> [f32; 3] {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}
