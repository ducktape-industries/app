//! The roll of tape. It turns in the air, and its tape runs off it, once round everything, and back onto it.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::{Eye, Grid, Model, Now, Play, Turning, rolls};
use crate::gpu::Gpu;
use crate::space::{
    Corner, Pose, Shape, V3, add, cross, dot, length, scaled, smooth, sub, through, unit,
};
use crate::stage::{Band, Mesh, Rung};

const CORE: f32 = 0.60;
const HALF: f32 = 0.32;
/// Where the tape leaves the roll and where it comes back to it, as angles.
const OFF: f32 = 1.80;
const ON: f32 = -FRAC_PI_2 - 0.12;
const SPEED: f32 = 1.15;
/// How far off the roll its last layer lies.
const LAYER: f32 = 1.012;

/// A roll a unit in radius that lies round z, its part 1 the whole of it.
pub(super) fn wound(dark: bool, half: f32) -> Shape {
    const Z: V3 = [0., 0., 1.];
    const Y: V3 = [0., 1., 0.];
    let [face, side, card, line] = if dark {
        [0.86, 0.46, 0.95, 0.10]
    } else {
        [0.20, 0.95, 0.80, 0.25]
    };
    let mut s = Shape::default();
    s.part(1).of(face, 0.25);
    let corner = |i: u8, across: f32| {
        let along = f32::from(i) / 72.;
        let (y, x) = (along * TAU).sin_cos();
        Corner {
            at: [x, y, half * (across * 2. - 1.)],
            way: [x, y, 0.],
            cloth: [along, across],
        }
    };
    for i in 0..72 {
        let [a, b] = [corner(i, 0.), corner(i + 1, 0.)];
        let [c, d] = [corner(i + 1, 1.), corner(i, 1.)];
        s.cloth([a, b, c]);
        s.cloth([a, c, d]);
    }
    let o = [0.; 3];
    s.of(card, 0.1)
        .ring(o, Z, Y, [CORE - 0.07, CORE], half * 2. + 0.03, 64);
    s.of(side, 0.2)
        .ring(o, Z, Y, [CORE, 0.998], half * 2. - 0.004, 72);
    let on_paper = (!dark).then_some([0.978, 1.0]);
    let layers = [0.73, 0.87].map(|r| [r - 0.007, r + 0.007]);
    for radii in layers.into_iter().chain(on_paper) {
        s.of(line, 0.).ring(o, Z, Y, radii, half * 2. + 0.002, 72);
    }
    for i in 0..3u8 {
        let a = f32::from(i) / 3. * TAU;
        let middle = 0.5 * (CORE + 1.);
        let at = [middle * a.cos(), middle * a.sin(), 0.];
        let sides = [1. - CORE, 0.010, half * 2. + 0.004];
        let pose = Pose::at(at).after(Pose::turn(Z, a));
        s.of(line, 0.).cuboid_in(pose, o, sides);
    }
    s
}

pub struct Roll {
    shape: Mesh,
    lean: f32,
    tone: f32,
}

fn out(a: f32) -> V3 {
    [a.cos(), a.sin(), 0.]
}

fn along(a: f32) -> V3 {
    [-a.sin(), a.cos(), 0.]
}

fn lies(y: f32, x: f32, z: f32) -> Pose {
    let [turned, tipped] = [Pose::turn([0., 1., 0.], y), Pose::turn([1., 0., 0.], x)];
    turned.after(tipped).after(Pose::turn([0., 0., 1.], z))
}

/// The tape in the air: it turns over once on its way, and comes back the way it left.
fn free(t: f32) -> Vec<Rung> {
    let wave = |i: f32, k: f32| k * (t * 0.8 + i * 1.9).sin();
    let (a, b) = (scaled(out(OFF), LAYER), scaled(out(ON), LAYER));
    let points = [
        add(a, along(OFF), -0.35),
        a,
        add(a, along(OFF), 0.42),
        [-1.20, 1.18 + wave(1., 0.06), 0.02],
        [-1.85 + wave(2., 0.05), 1.12 + wave(3., 0.08), -0.10],
        [-2.28 + wave(4., 0.06), 0.45, -0.20 + wave(5., 0.10)],
        [-2.10 + wave(6., 0.08), -0.45, -0.10 + wave(7., 0.12)],
        [-1.45, -1.10 + wave(8., 0.06), 0.],
        add(b, along(ON), -0.45),
        b,
        add(b, along(ON), 0.35),
    ];
    let way = through(&points, 11);
    let way = &way[11..way.len() - 11];
    let last = way.len() - 1;
    let (mut far, mut flat) = (0., [0., 0., 1.]);
    let whole: Vec<(V3, V3, V3, f32)> = (0..=last)
        .map(|i| {
            far += if i > 0 {
                length(sub(way[i], way[i - 1]))
            } else {
                0.
            };
            let ahead = unit(sub(way[(i + 1).min(last)], way[i.saturating_sub(1)]));
            flat = unit(add(flat, ahead, -dot(flat, ahead)));
            (way[i], ahead, flat, far)
        })
        .collect();
    let (_, ahead, flat, _) = whole[last];
    let over = dot(cross(flat, [0., 0., 1.]), ahead).atan2(flat[2]) + TAU;
    (whole.into_iter())
        .map(|(at, ahead, flat, own)| {
            let k = own / far;
            let sways = 0.35 * (k * TAU / 2.).sin() * (t * 0.7 + k * 5.).sin();
            let turned = over * smooth(k, 0.12, 0.90) + sways;
            let v = add(scaled(flat, turned.cos()), cross(ahead, flat), turned.sin());
            Rung {
                at,
                half: scaled(v, HALF),
                way: cross(ahead, v),
            }
        })
        .collect()
}

impl Model for Roll {
    fn shape(&self) -> &Mesh {
        &self.shape
    }

    fn now(&self, play: &Play, t: f32) -> Now<'_> {
        let run = t * SPEED + play.push * 0.5;
        let lies = lies(
            0.60 + 0.14 * (t * 0.33).sin(),
            0.16 + 0.08 * (t * 0.27 + 2.).sin(),
            self.lean + 0.09 * (t * 0.21).sin(),
        );
        let back_on = (1..=20u8).map(|i| {
            let way = scaled(out(ON + (OFF - ON) * f32::from(i) / 20.), LAYER);
            Rung {
                at: way,
                half: [0., 0., HALF],
                way,
            }
        });
        let tape = (free(t).into_iter().chain(back_on))
            .map(|rung| Rung {
                at: lies.moved(rung.at),
                half: lies.turned(rung.half),
                way: lies.turned(rung.way),
            })
            .collect();
        let coat = crate::space::Coat {
            tone: self.tone,
            gloss: 0.3,
        };
        Now {
            parts: vec![Pose::STILL, lies.after(Pose::turn([0., 0., 1.], run))],
            placed: Vec::new(),
            lines: Vec::new(),
            bands: vec![Band { at: tape, coat }],
        }
    }
}

pub(super) fn roll(gpu: &Gpu, grid: Grid, dark: bool) -> Turning<Roll> {
    const REACHES: [[f32; 2]; 9] = [
        [-2.60, 0.45],
        [-2.05, 1.40],
        [-2.40, -0.60],
        [-1.50, -1.42],
        [1., 0.],
        [0., 1.],
        [0., -1.],
        [0.7, 0.7],
        [0.7, -0.7],
    ];
    let (lean, room) = if grid.room.wide {
        (-0.72, 0.93)
    } else {
        (-0.06, 0.86)
    };
    let rests = lies(0.60, 0.16, lean);
    let ends: Vec<V3> = (REACHES.iter())
        .flat_map(|[x, y]| [-HALF, HALF].map(|z| rests.moved([*x, *y, z])))
        .collect();
    let eye = Eye {
        at: [-0.45, 0.05, 0.1],
        fov: 0.5,
        yaw: 0.05,
        pitch: 0.16,
        room,
        sway: 0.08,
        reach: 2.9,
    };
    let model = Roll {
        shape: Mesh::new(gpu, &wound(dark, HALF)),
        lean,
        tone: if dark { 0.86 } else { 0.20 },
    };
    let sun = ([-0.42, 0.40, 1.0], if dark { 0.46 } else { 0.62 });
    Turning::new(model, rolls(dark), grid, eye, &ends, sun)
}
