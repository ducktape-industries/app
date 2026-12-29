//! The points each figure is sampled from, on its surface and with the way each faces: solids of revolution, cards and
//! flat outlines given a thickness. The duck and its tape are the icon's own (`render::outlines_of_duck_and_tape`).

use super::{Dot, Part, Rotation, add, rotation, unit};
use ducktape_host::render::outlines_of_duck_and_tape;
use std::f32::consts::TAU;

const SURFACE_SAMPLE_SPACING: f32 = 0.016;

const EDGE: f32 = 0.8;

type Contour = Vec<[f32; 2]>;

fn count(length: f32) -> usize {
    (length / SURFACE_SAMPLE_SPACING).ceil().max(1.) as usize
}

fn across(from: f32, to: f32, n: usize) -> impl Iterator<Item = f32> {
    (0..n).map(move |i| from + (to - from) * (i as f32 + 0.5) / n as f32)
}

fn dot(at: [f32; 3], normal: [f32; 3], tone: f32) -> Dot {
    Dot {
        at,
        normal,
        tone,
        gloss: 0.35,
        part: Part::Body,
    }
}

pub(super) fn torus(big: f32, small: f32) -> Vec<Dot> {
    let mut dots = Vec::new();
    for u in across(0., TAU, count(TAU * (big + small))) {
        for v in across(0., TAU, count(TAU * small)) {
            let normal = [v.cos() * u.cos(), v.sin(), v.cos() * u.sin()];
            let r = big + small * v.cos();
            dots.push(dot([r * u.cos(), small * v.sin(), r * u.sin()], normal, 1.));
        }
    }
    dots
}

pub(super) fn pair() -> Vec<Dot> {
    let mut dots = sphere(0.7, Part::Body);
    dots.extend(sphere(0.16, Part::Moon));
    dots
}

fn sphere(r: f32, part: Part) -> Vec<Dot> {
    let mut dots = Vec::new();
    for lat in across(-TAU / 4., TAU / 4., count(TAU / 2. * r)) {
        let ring = r * lat.cos();
        for lon in across(0., TAU, count(TAU * ring)) {
            let normal = [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()];
            dots.push(Dot {
                part,
                ..dot(normal.map(|v| v * r), normal, 1.)
            });
        }
    }
    dots
}

pub(super) fn roll() -> Vec<Dot> {
    let (outer, inner, core, half, bevel) = (0.72, 0.42, 0.36, 0.24, 0.05);
    let tape = |at, normal, tone| Dot {
        gloss: 0.6,
        ..dot(at, normal, tone)
    };
    let card = |at, normal| Dot {
        gloss: 0.05,
        ..dot(at, normal, 0.5)
    };
    let mut dots = Vec::new();
    for u in across(0., TAU, count(TAU * outer)) {
        let (c, s) = (u.cos(), u.sin());
        for y in across(-half + bevel, half - bevel, count(2. * (half - bevel))) {
            dots.push(tape([outer * c, y, outer * s], [c, 0., s], 1.));
        }
        for a in across(0., TAU / 4., 6) {
            for side in [1., -1.] {
                let normal = [a.cos() * c, side * a.sin(), a.cos() * s];
                let r = outer - bevel + bevel * a.cos();
                let y = side * (half - bevel + bevel * a.sin());
                dots.push(tape([r * c, y, r * s], normal, 1.));
            }
        }
        for r in across(inner, outer - bevel, count(outer - bevel - inner) * 2) {
            let band = match (r * 6.).fract() < 0.5 {
                true => 0.82,
                false => 1.,
            };
            dots.push(tape([r * c, half, r * s], [0., 1., 0.], band));
            dots.push(tape([r * c, -half, r * s], [0., -1., 0.], band));
        }
        for r in across(core, inner, count(inner - core) * 2) {
            dots.push(card([r * c, half, r * s], [0., 1., 0.]));
            dots.push(card([r * c, -half, r * s], [0., -1., 0.]));
        }
        for y in across(-half, half, count(2. * half)) {
            dots.push(card([core * c, y, core * s], [-c, 0., -s]));
        }
    }
    let curl = 0.35;
    for x in across(0., 0.55, count(0.6)) {
        let normal = unit([-2. * curl * x, 0., 1.]);
        for y in across(-half + bevel, half - bevel, count(2. * half)) {
            dots.push(tape([x, y, outer + curl * x * x], normal, 1.));
        }
    }
    dots
}

pub(super) fn card() -> Vec<Dot> {
    let (w, h, thick) = (0.62, 0.84, 0.03);
    let mut dots = Vec::new();
    for x in across(-w, w, count(2. * w)) {
        for y in across(-h, h, count(2. * h)) {
            let tone = match (y * 5.5).rem_euclid(1.) < 0.4 {
                true => 0.55,
                false => 1.,
            };
            dots.push(dot([x, y, -thick], [0., 0., -1.], tone));
            dots.push(dot([x, y, thick], [0., 0., 1.], tone));
        }
        for side in [1., -1.] {
            for z in across(-thick, thick, 3) {
                dots.push(dot([x, side * h, z], [0., side, 0.], 0.8));
            }
        }
    }
    for y in across(-h, h, count(2. * h)) {
        for side in [1., -1.] {
            for z in across(-thick, thick, 3) {
                dots.push(dot([side * w, y, z], [side, 0., 0.], 0.8));
            }
        }
    }
    dots
}

fn lit(on: bool, else_only: f32) -> f32 {
    match on {
        true => 1.,
        false => else_only,
    }
}

pub(super) fn computer() -> Vec<Dot> {
    let line = |y: f32, at: f32| (y - at).abs() < 0.05;
    let screen = |x: f32, y: f32| {
        let frame = x.abs() > 0.74 || y.abs() > 0.46;
        let words = x > -0.55 && (line(y, -0.16) && x < 0.1 || line(y, 0.1) && x < 0.4);
        lit(frame || words, 0.2)
    };
    let keyboard = |x: f32, y: f32| {
        let among = x.abs() < 0.68 && y > -0.36 && y < 0.14;
        let key = (y * 7.).rem_euclid(1.) < 0.62 && (x * 6.5).rem_euclid(1.) < 0.74;
        lit(!(among && key), 0.42)
    };
    let lid = extruded(&[oblong(0.82, 0.54)], 0.03, screen);
    let base = extruded(&[oblong(0.82, 0.48)], 0.035, keyboard);
    let mut dots = put(lid, rotation(-0.22, 0., 0.), [0., -0.22, 0.42], 1.);
    dots.extend(put(
        base,
        rotation(-TAU / 4., 0., 0.),
        [0., 0.34, -0.16],
        1.,
    ));
    dots
}

pub(super) fn pond() -> Vec<Dot> {
    let shore: Contour = across(0., TAU, 90).map(|u| [u.cos(), u.sin()]).collect();
    let water = |[x, z]: [f32; 2]| Dot {
        gloss: 0.9,
        part: Part::Water,
        ..dot([x, 0., z], [0., -1., 0.], 1.)
    };
    filled_by_the_even_odd_rule(&[shore])
        .into_iter()
        .map(water)
        .collect()
}

pub(super) fn duck() -> Vec<Dot> {
    let (tall, half) = (2.28, 0.156);
    let [duck, tape] = outlines_of_duck_and_tape();
    let ends = |axis: usize| {
        let along = duck.iter().flatten().map(move |at| at[axis]);
        along.fold((f32::MAX, f32::MIN), |(from, to), at| {
            (from.min(at), to.max(at))
        })
    };
    let ((left, right), (top, bottom)) = (ends(0), ends(1));
    let scale = tall / (bottom - top);
    let middle = [(left + right) / 2., (top + bottom) / 2.];
    let sized = |contours: &[Contour]| -> Vec<Contour> {
        let sized = |at: &[f32; 2]| [0, 1].map(|axis| (at[axis] - middle[axis]) * scale);
        let contours = contours.iter();
        contours
            .map(|line| line.iter().map(sized).collect())
            .collect()
    };
    let mut dots = extruded(&sized(&duck), half, |_, _| 1.);
    for [x, y] in filled_by_the_even_odd_rule(&sized(&tape)) {
        dots.extend([-1., 1.].map(|side| Dot {
            part: Part::Tape,
            ..dot([x, y, side * (half + 0.036)], [0., 0., side], 1.)
        }));
    }
    dots
}

pub(super) fn ducks(followers: usize) -> Vec<Dot> {
    const FOLLOW: [([f32; 3], f32, f32); 3] = [
        ([-0.36, 0.26, -0.1], 0.333, 1.),
        ([-0.86, 0.28, 0.], 0.333, 1.),
        ([-0.6, -0.34, 0.35], 0.3, 0.62),
    ];
    let upright = rotation(0., 0., 0.);
    let plain: Vec<Dot> = duck()
        .into_iter()
        .filter(|dot| dot.part != Part::Tape)
        .collect();
    let mut dots = put(duck(), upright, [0.48, -0.12, -0.15], 0.65);
    for (at, scale, tone) in FOLLOW.into_iter().take(followers) {
        let follower = put(plain.clone(), upright, at, scale);
        dots.extend(follower.into_iter().map(|dot| Dot {
            tone: dot.tone * tone,
            ..dot
        }));
    }
    dots
}

pub(super) fn room() -> Vec<Dot> {
    let leaning = |[x, y]: [f32; 2]| [x - 0.2 * y, y];
    let bar = |[x, y]: [f32; 2], [w, h]: [f32; 2]| {
        let bar: Contour = oblong(w, h)
            .into_iter()
            .map(|[a, b]| leaning([x + a, y + b]))
            .collect();
        extruded(&[bar], 0.168, |_, _| 1.)
    };
    let mut dots = bar([-0.384, 0.], [0.138, 0.92]);
    dots.extend(bar([0.384, 0.], [0.138, 0.92]));
    dots.extend(bar([0., -0.36], [0.96, 0.138]));
    dots.extend(bar([0., 0.36], [0.96, 0.138]));
    dots
}

pub(super) fn message() -> Vec<Dot> {
    let (w, h, round, up) = (1.064, 0.694, 0.29, 0.134);
    let corner = |x: f32, y: f32, from: f32| {
        across(from, from + TAU / 4., 16)
            .map(move |u| [x + round * u.cos(), y - up + round * u.sin()])
    };
    let (x, y) = (w - round, h - round);
    let tail = [[-0.2, h - up], [-0.69, h - up + 0.38], [-0.69, h - up]];
    let bubble: Contour = corner(x, y, 0.)
        .chain(tail)
        .chain(corner(-x, y, TAU / 4.))
        .chain(corner(-x, -y, TAU / 2.))
        .chain(corner(x, -y, TAU * 0.75))
        .collect();
    let written = |x: f32, y: f32| {
        let lines = [(-0.29, 0.69), (0., 0.45), (0.29, 0.11)];
        let on = |(at, to): (f32, f32)| (y + up - at).abs() < 0.067 && x > -0.69 && x < to;
        lit(!lines.into_iter().any(on), 0.3)
    };
    extruded(&[bubble], 0.134, written)
}

fn put(dots: Vec<Dot>, turn: Rotation, to: [f32; 3], scale: f32) -> Vec<Dot> {
    let put = |dot: Dot| Dot {
        at: add(turn.apply(dot.at.map(|v| v * scale)), to),
        normal: turn.apply(dot.normal),
        ..dot
    };
    dots.into_iter().map(put).collect()
}

fn oblong(w: f32, h: f32) -> Contour {
    vec![[-w, -h], [w, -h], [w, h], [-w, h]]
}

fn sides(contours: &[Contour]) -> impl Iterator<Item = ([f32; 2], [f32; 2])> {
    contours.iter().flat_map(|line| {
        let next = line.iter().cycle().skip(1);
        line.iter().copied().zip(next.copied())
    })
}

fn filled_by_the_even_odd_rule(contours: &[Contour]) -> Vec<[f32; 2]> {
    let ys = contours.iter().flatten().map(|at| at[1]);
    let (top, bottom) = ys.fold((f32::MAX, f32::MIN), |(top, bottom), y| {
        (top.min(y), bottom.max(y))
    });
    let mut inside = Vec::new();
    for y in across(top, bottom, count(bottom - top)) {
        let mut crossed: Vec<f32> = sides(contours)
            .filter(|(from, to)| (from[1] <= y) != (to[1] <= y))
            .map(|(from, to)| from[0] + (to[0] - from[0]) * (y - from[1]) / (to[1] - from[1]))
            .collect();
        crossed.sort_by(f32::total_cmp);
        for ends in crossed.chunks_exact(2) {
            let along = across(ends[0], ends[1], count(ends[1] - ends[0]));
            inside.extend(along.map(|x| [x, y]));
        }
    }
    inside
}

fn extruded(contours: &[Contour], half: f32, tone: impl Fn(f32, f32) -> f32) -> Vec<Dot> {
    let mut dots = Vec::new();
    for [x, y] in filled_by_the_even_odd_rule(contours) {
        for side in [-1., 1.] {
            dots.push(dot([x, y, side * half], [0., 0., side], tone(x, y)));
        }
    }
    for ([x, y], to) in sides(contours) {
        let (w, h) = (to[0] - x, to[1] - y);
        let long = w.hypot(h);
        for along in across(0., 1., count(long)) {
            for z in across(-half, half, count(2. * half)) {
                let normal = unit([h, -w, 0.]);
                dots.push(dot([x + w * along, y + h * along, z], normal, EDGE));
            }
        }
    }
    dots
}
