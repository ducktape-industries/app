//! The engine: eight in a row with nothing round them. A crank, rods, pistons and valves, on top a servo for each, and everything is
//! wired. Two ducks keep it running, each with a wire of it in its bill.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::ducks::{Does, Ducks, Neck, stood};
use super::{Eye, Grid, Model, Now, Play, Turning, breaks, ducks, fit};
use crate::gpu::Gpu;
use crate::space::{Coat, Pose, Shape, V3, add, between, chance, smooth, through};
use crate::stage::{Line, Mesh};

const MANY: usize = 8;
const APART: f32 = 0.62;
/// How far the crank's pins stand off, and how long a rod is.
const THROW: f32 = 0.24;
const ROD: f32 = 0.86;
/// The far ends of the row.
const END: f32 = MANY as f32 / 2. * APART + 0.12;
const FLOOR: f32 = -2.36;
const X: V3 = [1., 0., 0.];
const Y: V3 = [0., 1., 0.];
const Z: V3 = [0., 0., 1.];
/// Where on its turn each pin is, in quarters.
const PINS: [f32; MANY] = [0., 1., 3., 2., 2., 3., 1., 0.];

/// The parts that move, each by itself; what is counted has one for each cylinder.
const STILL: usize = 0;
const CRANK: usize = 1;
const CAM: usize = 2;
const FANS: [usize; 2] = [3, 4];
const PISTON: usize = 5;
const RODS: usize = PISTON + MANY;
const VALVE: usize = RODS + MANY;
const SPRING: usize = VALVE + MANY;
const ROCKER: usize = SPRING + MANY;
const SERVO: usize = ROCKER + MANY;
const PARTS: usize = SERVO + MANY;
const FANS_AT: [V3; 2] = [[-1.46, -0.74, 0.34], [-0.86, -0.74, 0.34]];
const CHAIN: usize = 34;
const HUB: V3 = [END + 0.30, 2.62, 0.30];

fn across(i: usize) -> f32 {
    (i as f32 - (MANY as f32 - 1.) / 2.) * APART
}

fn pin(i: usize) -> f32 {
    PINS[i] * FRAC_PI_2
}

/// Where the lobe that opens a cylinder's valve is on the camshaft.
fn lobe(i: usize) -> f32 {
    pin(i) / 2. + i as f32 * 0.9
}

/// A way off the crank's axis.
fn off(a: f32) -> V3 {
    [0., a.cos(), a.sin()]
}

/// The servos stand as someone left them.
fn seat(i: usize) -> Pose {
    let by = |j: i32| chance(i as i32, j);
    let at = [
        across(i) + (by(1) - 0.5) * 0.12,
        2.52 + by(2) * 0.10,
        -0.16 + (by(3) - 0.5) * 0.14,
    ];
    let turned = Pose::turn(Y, (by(4) - 0.5) * 0.9);
    let tipped = Pose::turn(X, (by(5) - 0.5) * 0.5);
    Pose::at(at).after(turned).after(tipped)
}

/// White metal, iron, black, the frame, and the wires.
#[derive(Clone, Copy)]
struct Tones {
    white: f32,
    iron: f32,
    black: f32,
    frame: f32,
    wire: f32,
    thin: f32,
    link: f32,
}

const ON_BLACK: Tones = Tones {
    white: 0.95,
    iron: 0.5,
    black: 0.10,
    frame: 0.9,
    wire: 0.95,
    thin: 0.6,
    link: 0.9,
};
const ON_PAPER: Tones = Tones {
    white: 0.92,
    iron: 0.22,
    black: 0.04,
    frame: 0.16,
    wire: 0.05,
    thin: 0.3,
    link: 0.1,
};

fn crank(s: &mut Shape, m: &Tones) {
    s.part(CRANK);
    for i in 0..=MANY {
        let x = across(i) - APART / 2.;
        let ends = ([x - 0.055, 0., 0.], [x + 0.055, 0., 0.]);
        s.of(m.white, 0.5).tube(ends.0, ends.1, [0.115; 2], 16);
    }
    for i in 0..MANY {
        let up = off(pin(i));
        let side = |d: f32, k: f32| add([across(i) + d, 0., 0.], up, k);
        s.of(m.white, 0.6)
            .tube(side(-0.12, THROW), side(0.12, THROW), [0.09; 2], 14);
        for d in [-0.15, 0.15] {
            let down = off(pin(i) + PI);
            let round = [-1.05, 1.05];
            s.of(m.iron, 0.4)
                .arc(side(d, 0.), X, down, [0., 0.36], 0.085, round, 12)
                .ring(side(d, THROW * 0.55), X, up, [0., 0.19], 0.085, 16);
        }
    }
    let wheel = [-END - 0.16, 0., 0.];
    s.of(m.white, 0.4)
        .ring(wheel, X, Y, [0.84, 0.90], 0.09, 64)
        .toned(m.iron)
        .ring(wheel, X, Y, [0., 0.15], 0.20, 20);
    for i in 0..6u8 {
        let u = off(f32::from(i) / 6. * TAU);
        let spoke = (add(wheel, u, 0.12), add(wheel, u, 0.86));
        s.toned(m.white).bar(spoke.0, spoke.1, [0.022, 0.045], X);
    }
    for i in 0..44u8 {
        let u = off(f32::from(i) / 44. * TAU);
        let tooth = (add(wheel, u, 0.89), add(wheel, u, 0.945));
        s.toned(m.iron).bar(tooth.0, tooth.1, [0.035, 0.07], X);
    }
    let shaft = (add(wheel, X, -0.16), add(wheel, X, 0.2));
    s.of(m.black, 0.5).tube(shaft.0, shaft.1, [0.07; 2], 14);
    let far = [END + 0.14, 0., 0.];
    s.toned(m.iron).ring(far, X, Y, [0., 0.24], 0.10, 24);
}

fn camshaft(s: &mut Shape, m: &Tones) {
    let ends = ([-END, 0., 0.], [END + 0.2, 0., 0.]);
    s.part(CAM)
        .of(m.white, 0.6)
        .tube(ends.0, ends.1, [0.05; 2], 12);
    for i in 0..MANY {
        let (at, u) = ([across(i), 0., 0.], off(lobe(i)));
        s.ring(at, X, u, [0., 0.10], 0.10, 14)
            .ring(add(at, u, 0.08), X, u, [0., 0.055], 0.10, 10);
    }
    let far = [END + 0.14, 0., 0.];
    s.toned(m.iron).ring(far, X, Y, [0.26, 0.40], 0.08, 28);
    for i in 0..4 {
        let u = off(f32::from(i as u8) * FRAC_PI_2);
        s.bar(far, add(far, u, 0.3), [0.06; 2], X);
    }
}

fn cylinder(s: &mut Shape, i: usize, m: &Tones) {
    let x = across(i);
    let at = |y: f32| [x, y, 0.];
    let over = |y: f32| [x, y, 0.12];
    s.part(PISTON + i)
        .of(m.white, 0.3)
        .tube(at(-0.10), at(0.06), [0.225; 2], 24)
        .tube(at(0.19), at(0.25), [0.225; 2], 24);
    for h in [0.06, 0.125] {
        s.of(m.black, 0.)
            .pipe(at(h), at(h + 0.035), [0.205; 2], 20, false)
            .toned(m.white)
            .tube(at(h + 0.035), at(h + 0.065), [0.225; 2], 24);
    }
    s.toned(m.black)
        .tube([x, 0., 0.20], [x, 0., 0.232], [0.055; 2], 12);
    s.part(RODS + i)
        .of(m.white, 0.4)
        .ring(at(0.), X, Y, [0.085, 0.155], 0.13, 20)
        .ring(at(ROD), X, Y, [0., 0.10], 0.12, 16)
        .bar(at(0.13), at(ROD - 0.08), [0.045, 0.13], X)
        .toned(m.iron)
        .bar(at(0.18), at(ROD - 0.14), [0.09, 0.05], X);
    s.part(VALVE + i)
        .of(m.white, 0.6)
        .tube(over(1.50), over(1.98), [0.022; 2], 8)
        .tube(over(1.90), over(1.93), [0.095; 2], 14)
        .tube(over(1.46), over(1.50), [0.10, 0.03], 14);
    s.part(SPRING + i)
        .of(m.white, 0.5)
        .coil(over(1.62), 0.075, 0.29, 4.5, 0.016);
    s.part(ROCKER + i)
        .of(m.black, 0.5)
        .bar([x, 2.03, 0.17], [x, 2.05, -0.06], [0.085, 0.07], Y)
        .bar([x, 2.05, -0.02], [x, 1.98, -0.34], [0.085, 0.07], Y)
        .toned(m.white)
        .tube(
            [x - 0.06, 2.05, -0.06],
            [x + 0.06, 2.05, -0.06],
            [0.065; 2],
            12,
        );
    let seat = seat(i);
    s.part(STILL)
        .of(m.black, 0.35)
        .cuboid_in(seat, [0.; 3], [0.30, 0.22, 0.34])
        .cuboid_in(seat, [0., -0.02, 0.], [0.42, 0.035, 0.18])
        .toned(m.white)
        .cuboid_in(seat, [0.02, 0.112, 0.02], [0.17, 0.004, 0.16]);
    s.part(SERVO + i)
        .of(m.white, 0.4)
        .tube([0., 0., 0.17], [0., 0., 0.205], [0.075; 2], 14)
        .bar([0., 0., 0.20], [0.30, 0., 0.20], [0.05, 0.022], Z)
        .tube([0.29, 0., 0.18], [0.29, 0., 0.25], [0.025; 2], 8);
}

/// What stands still: the deck, half a sleeve behind each piston with its fins, rails and legs.
fn frame(s: &mut Shape, m: &Tones) {
    let long = MANY as f32 * APART;
    s.part(STILL)
        .of(m.frame, 0.2)
        .cuboid([0., 1.56, 0.], [long + 0.1, 0.032, 0.62])
        .toned(m.iron)
        .cuboid([0., 1.64, -0.30], [long, 0.10, 0.05])
        .toned(m.frame)
        .cuboid([0., 2.335, -0.22], [long + 0.5, 0.020, 0.045]);
    for side in [-1., 0., 1.] {
        let x = side * (END - 0.03);
        s.bar([x, 1.58, -0.27], [x, 2.34, -0.22], [0.022; 2], Z);
    }
    s.of(m.white, 0.5)
        .tube([-END, 2.05, -0.06], [END, 2.05, -0.06], [0.032; 2], 10);
    for i in 0..MANY {
        let (x, back) = (across(i), [0., 0., -1.]);
        let round = [-1.45, 1.45];
        s.of(m.iron, 0.2)
            .arc([x, 1.13, 0.], Y, back, [0.24, 0.265], 0.80, round, 14);
        for j in 0..7u8 {
            let tone = if j % 2 == 1 { m.white } else { m.iron };
            let at = [x, 0.80 + f32::from(j) * 0.115, 0.];
            s.of(tone, 0.1)
                .arc(at, Y, back, [0.25, 0.305], 0.028, [-1.5, 1.5], 14);
        }
        let [low, plug, top] =
            [[1.60, 0.24], [1.80, 0.30], [1.90, 0.33]].map(|[y, z]| [x - 0.17, y, z]);
        s.toned(m.white)
            .tube(low, plug, [0.035, 0.028], 10)
            .toned(m.black)
            .tube(plug, top, [0.045, 0.03], 10);
    }
    for i in 0..=MANY {
        let x = across(i) - APART / 2.;
        s.toned(m.iron)
            .bar([x, -0.36, 0.], [x, -0.10, 0.], [0.07, 0.22], Z)
            .cuboid([x, -0.42, 0.], [0.06, 0.06, 0.72]);
    }
    for z in [-0.36, 0.36] {
        s.of(m.frame, 0.2)
            .cuboid([0., -0.42, z], [long + 0.6, 0.038, 0.030]);
    }
    for (end, side) in [(-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
        let top = [end * (END - 0.02), -0.42, side * 0.36];
        let foot = [end * (END + 0.16), FLOOR + 0.01, side * 0.74];
        let post = (
            [end * END, 1.55, side * 0.26],
            [end * END, -0.42, side * 0.34],
        );
        s.of(m.frame, 0.2)
            .bar(top, foot, [0.026; 2], Z)
            .cuboid(foot, [0.13, 0.016, 0.09])
            .toned(m.iron)
            .bar(post.0, post.1, [0.024; 2], Z);
    }
}

/// What hangs under and beside it: where the leads meet, a box with two fans, and one with its knobs.
fn boxes(s: &mut Shape, m: &Tones) {
    let [x, _, z] = HUB;
    s.of(m.black, 0.4)
        .tube([x, 2.20, z], HUB, [0.15, 0.13], 18)
        .toned(m.frame)
        .bar([x, 2.22, z], [END - 0.03, 2.30, -0.22], [0.05; 2], Z);
    s.of(m.black, 0.3)
        .cuboid([-1.15, -0.74, 0.02], [1.30, 0.50, 0.62])
        .of(m.white, 0.2)
        .cuboid([0.62, -0.68, 0.02], [1.70, 0.38, 0.60]);
    for at in FANS_AT {
        s.of(m.white, 0.3).ring(at, Z, Y, [0.205, 0.235], 0.03, 28);
    }
    for i in 0..7u8 {
        let x = f32::from(i) * 0.15;
        let knob = ([x, -0.74, 0.31], [x, -0.74, 0.38]);
        s.of(m.black, 0.4).tube(knob.0, knob.1, [0.042, 0.036], 12);
    }
    s.of(m.black, 0.)
        .cuboid([0.30, -0.58, 0.325], [0.80, 0.10, 0.012])
        .of(m.black, 0.5)
        .tube([1.24, -0.66, 0.31], [1.24, -0.66, 0.37], [0.11, 0.10], 20);
    for (part, o) in FANS.into_iter().zip(FANS_AT) {
        s.part(part);
        for i in 0..5u8 {
            let (sin, cos) = (f32::from(i) / 5. * TAU).sin_cos();
            let (u, v) = ([cos, sin, 0.], [-sin, cos, 0.]);
            let at = |r: f32, by: f32, z: f32| add(add(add(o, u, r), v, by), Z, z);
            let corners = [
                at(0.05, 0., 0.),
                at(0.19, 0., 0.),
                at(0.15, 0.11, -0.03),
                at(0.05, 0.05, -0.03),
            ];
            s.of(m.iron, 0.4).flat(corners, Z);
        }
    }
}

fn shape(m: &Tones) -> Shape {
    let mut s = Shape::default();
    crank(&mut s, m);
    camshaft(&mut s, m);
    for i in 0..MANY {
        cylinder(&mut s, i, m);
    }
    frame(&mut s, m);
    boxes(&mut s, m);
    s
}

/// Everything thin at a moment. No wire is ever quite still.
struct Wires {
    t: f32,
    tones: Tones,
    lines: Vec<Line>,
}

impl Wires {
    fn quiver(&self, i: usize, k: f32) -> V3 {
        let (t, i) = (self.t, i as f32);
        [
            (t * 7.1 + i * 2.3).sin() * k,
            (t * 9.7 + i * 1.1).sin() * k,
            (t * 6.3 + i * 3.1).sin() * k,
        ]
    }

    fn put(&mut self, at: Vec<V3>, r: f32, tone: f32, gloss: f32) {
        let coat = Coat { tone, gloss };
        self.lines.push(Line { at, r, coat });
    }

    fn wire(&mut self, at: Vec<V3>, r: f32) {
        self.put(at, r, self.tones.wire, 0.3);
    }

    fn thin(&mut self, at: Vec<V3>, r: f32) {
        self.put(at, r, self.tones.thin, 0.3);
    }

    /// To one plug from where the leads meet, from its servo to the next, and down past its cylinder.
    fn of_cylinder(&mut self, i: usize, plug: V3) {
        let (n, k) = (i as f32, self.quiver(i, 0.03));
        let over = add(
            between(plug, HUB, 0.45),
            [0., 0.32 + n * 0.05 + k[1], 0.42 - n * 0.03 + k[2]],
            1.,
        );
        let lead = [
            plug,
            add(plug, [0.02, 0.22, 0.10], 1.),
            over,
            add(HUB, [-0.12, 0.10, (n - 3.5) * 0.02], 1.),
            HUB,
        ];
        self.wire(through(&lead, 7), 0.0094);
        let own = seat(i);
        let a = own.moved([0.10, 0.10, -0.12]);
        let b = if i + 1 < MANY {
            seat(i + 1).moved([-0.10, 0.10, -0.12])
        } else {
            add(a, [0.5, -0.4, -0.1], 1.)
        };
        for j in 0..3u8 {
            let (by, one) = (f32::from(j), |k: i32| chance(i as i32, i32::from(j) + k));
            let loom = [
                add(a, [by * 0.03, 0., 0.], 1.),
                add(a, [0.06, 0.20 + 0.10 * one(20) + k[0], 0.05 * by], 1.),
                add(
                    between(a, b, 0.6),
                    [0., 0.24 + 0.20 * one(30) + k[1], (one(40) - 0.5) * 0.34],
                    1.,
                ),
                add(b, [by * -0.03, 0., 0.], 1.),
            ];
            let at = through(&loom, 6);
            if j == 1 {
                self.thin(at, 0.0040);
            } else {
                self.wire(at, 0.0040);
            }
        }
        let (c, x) = (own.moved([-0.12, -0.05, 0.10]), across(i));
        let down = [
            c,
            add(c, [-0.10, -0.10, 0.26 + k[0]], 1.),
            [x + 0.22, 1.95 + k[1], 0.44 + k[2]],
            [x + 0.26, 1.35, 0.34],
            [x + 0.30 + k[0], 0.40, 0.42 + k[2]],
            [x + 0.31, -0.38, 0.37],
        ];
        let at = through(&down, 5);
        if i % 3 == 1 {
            self.thin(at, 0.0043);
        } else {
            self.wire(at, 0.0043);
        }
    }

    /// Loops under the rails, a coil at the far end, what it hangs from and stands on, and long ones that leave the picture.
    fn loose(&mut self) {
        /// From where to where, how low, on which side, and how thick.
        const LOOPS: [[f32; 5]; 8] = [
            [-2.4, -0.5, 1.15, 0.38, 0.0108],
            [-1.9, 0.3, 0.55, 0.40, 0.0065],
            [-1.0, 1.9, 0.95, 0.42, 0.0108],
            [-0.4, 0.9, 0.42, 0.40, 0.0050],
            [0.2, 2.2, 0.62, 0.44, 0.0065],
            [0.9, 2.5, 0.60, 0.36, 0.0086],
            [1.5, 2.45, 0.45, -0.36, 0.0065],
            [-2.3, 1.2, 1.40, -0.36, 0.0079],
        ];
        for (i, [from, to, low, z, r]) in LOOPS.into_iter().enumerate() {
            let k = self.quiver(i, 0.05);
            let at = (0..=16u8)
                .map(|j| {
                    let t = f32::from(j) / 16.;
                    let hangs = 4. * t * (1. - t);
                    [
                        from + (to - from) * t + k[0] * hangs,
                        -0.46 - (low + k[1]) * hangs,
                        z + (0.10 + k[2]) * hangs,
                    ]
                })
                .collect();
            self.wire(at, r);
        }
        for i in 0..6 {
            let ([k, l, _], low) = (self.quiver(i + 9, 0.02), i as f32 * 0.05);
            let x = END + 0.05 + i as f32 * 0.022;
            let coil = [
                [x, -0.44, 0.40],
                [x + 0.13 + k, -0.75, 0.46],
                [x + 0.10 + k, -1.45 - low + l, 0.47],
                [x - 0.03, -1.70 - low, 0.46],
                [x - 0.13 + k, -1.35, 0.45],
                [x - 0.10, -0.72, 0.44],
                [x, -0.44, 0.40],
            ];
            self.wire(through(&coil, 5), 0.0054);
        }
        let stays = [
            ([-1.9, -0.47, 0.2], [-1.9, FLOOR, 0.2]),
            ([1.6, -0.47, 0.2], [1.6, FLOOR, 0.2]),
            ([-0.9, 2.35, -0.22], [-0.95, 5.4, -0.3]),
            ([END, 2.35, -0.22], [END + 0.05, 5.4, -0.3]),
        ];
        for (i, (a, b)) in stays.into_iter().enumerate() {
            let middle = add(between(a, b, 0.5), self.quiver(i + 30, 0.008), 1.);
            self.thin(vec![a, middle, b], 0.0043);
            let buckle = vec![between(a, b, 0.42), between(a, b, 0.52)];
            self.put(buckle, 0.032, 0.8, 0.3);
        }
        for i in 0..3 {
            let (k, n) = (self.quiver(i + 50, 0.06), i as f32);
            let along = [
                [-1.7 + n * 0.28, -0.98, 0.20],
                [-1.72 + n * 0.3 + k[0], -1.5, 0.30],
                [-1.9 + n * 0.4, -2.15 + k[1] * 0.3, 0.75 + n * 0.1],
                [-1.2 + n * 0.7, -2.34, 1.15 - n * 0.25 + k[2]],
                [0.6 + n * 0.5, -2.34, 0.6 + n * 0.35],
                [2.2 + n * 0.6, -2.34, 1.1 + n * 0.1],
                [6.5, -2.34, 1.9 - n * 0.8],
            ];
            self.wire(through(&along, 8), 0.0086 - n * 0.0014);
        }
        let k = self.quiver(60, 0.05);
        let round = [
            [-END - 0.02, 2.33, -0.18],
            [-END - 0.42 + k[0], 1.7, -0.02],
            [-END - 0.40 + k[0], 0.6 + k[1], -0.40],
            [-END - 0.05, -0.2, -0.42],
        ];
        self.wire(through(&round, 8), 0.0072);
    }

    /// The chain at the far end, a link at a time.
    fn chain(&mut self, turned: f32) {
        const SMALL: f32 = 0.25;
        const BIG: f32 = 0.41;
        const CAM_AT: [f32; 2] = [1.84, -0.36];
        let high = CAM_AT[0].hypot(CAM_AT[1]);
        let way = CAM_AT.map(|x| x / high);
        let out = [way[1], -way[0]];
        let x = END + 0.14;
        for i in 0..CHAIN {
            let u = (i as f32 / CHAIN as f32 + turned * 0.036).rem_euclid(1.);
            let straight = |k: f32, side: f32| {
                let r = (SMALL + (BIG - SMALL) * k) * side;
                [0, 1].map(|e| way[e] * high * k + out[e] * r)
            };
            let round = |o: [f32; 2], r: f32, a: f32| {
                let (s, c) = a.sin_cos();
                [0, 1].map(|e| o[e] + r * (out[e] * c + way[e] * s))
            };
            let [y, z] = if u < 0.32 {
                straight(u / 0.32, 1.)
            } else if u < 0.60 {
                round(CAM_AT, BIG, (u - 0.32) / 0.28 * PI)
            } else if u < 0.92 {
                straight(1. - (u - 0.60) / 0.32, -1.)
            } else {
                round([0.; 2], -SMALL, (u - 0.92) / 0.08 * PI)
            };
            let tone = if i % 2 == 1 { 0.9 } else { 0.1 };
            self.put(vec![[x - 0.05, y, z], [x + 0.05, y, z]], 0.024, tone, 0.3);
        }
    }

    /// One duck on the near end of the top rail and one on the floor, each pulling at what it holds.
    fn ducks(&mut self) -> [Does; 2] {
        const BILL: V3 = [0.66, 0.80, 0.];
        let t = self.t;
        let pull =
            |often: f32, k: f32| (t * 5.3 + k).sin() * smooth((t * often + k).sin(), -0.2, 0.5);
        let (upper, lower) = (pull(0.9, 2.), pull(0.7, 0.));
        let top = stood([-END - 0.02 - 0.05 * upper, 2.37, -0.22], 0.05, 1.10)
            .after(Pose::turn(Z, 0.05 * upper));
        let floor = stood([1.25 + 0.08 * lower, FLOOR, 1.45], PI - 0.25, 1.55)
            .after(Pose::turn(Z, 0.08 + 0.07 * lower));
        let (a, b) = (top.moved(BILL), floor.moved(BILL));
        let servo = seat(1).moved([0., 0.1, 0.1]);
        let held = add(between(a, servo, 0.5), [0., -0.12, 0.1], 1.);
        self.wire(through(&[a, held, servo], 8), 0.0094);
        for (x, y, down, slack, r) in [
            (-1.0, -0.98, [-0.85, -1.45, 0.60], 0.16, 0.0122),
            (-0.4, -0.90, [-0.35, -1.25, 0.60], 0.05, 0.0086),
        ] {
            let held = add(between(down, b, 0.6), Y, -slack);
            self.wire(through(&[[x, y, 0.30], down, held, b], 8), r);
        }
        let does = |stand: Pose, legs: [f32; 2]| Does {
            legs: Some(legs),
            ..Does::at(stand, Neck::Up)
        };
        [does(top, [0.15, -0.20]), does(floor, [0.35, -0.25])]
    }
}

pub struct Engine {
    shape: Mesh,
    tones: Tones,
    ducks: Ducks,
}

impl Model for Engine {
    fn shape(&self) -> &Mesh {
        &self.shape
    }

    fn now(&self, play: &Play, t: f32) -> Now<'_> {
        let turned = t * TAU * 0.46 + play.push;
        let mut wires = Wires {
            t,
            tones: self.tones,
            lines: Vec::new(),
        };
        let mut parts = vec![Pose::STILL; PARTS];
        parts[CRANK] = Pose::turn(X, turned);
        parts[CAM] = Pose::at([0., 1.84, -0.36]).after(Pose::turn(X, turned / 2.));
        for ((part, at), speed) in FANS.into_iter().zip(FANS_AT).zip([9., -7.3]) {
            parts[part] = Pose::turn_about(Z, t * speed, at);
        }
        for i in 0..MANY {
            let at = off(pin(i) + turned).map(|k| k * THROW);
            let high = at[1] + (ROD * ROD - at[2] * at[2]).sqrt();
            let lift = (lobe(i) + turned / 2. + 2.4).cos().max(0.).powi(3) * 0.11;
            parts[PISTON + i] = Pose::at([0., high, 0.]);
            parts[RODS + i] = Pose::at(at).after(Pose::turn(X, (-at[2] / ROD).asin()));
            parts[VALVE + i] = Pose::at([0., -lift, 0.]);
            parts[SPRING + i] = Pose::pressed(1. - lift / 0.31, 1.62);
            parts[ROCKER + i] = Pose::turn_about(X, lift * 4.2, [0., 2.05, -0.06]);
            let arm = -FRAC_PI_2 + 0.75 * (turned + i as f32 * 1.7).sin();
            parts[SERVO + i] = seat(i).after(Pose::turn(Z, arm));
            let tip = seat(i).moved([0.29 * arm.cos(), 0.29 * arm.sin(), 0.24]);
            let rocker = parts[ROCKER + i].moved([across(i), 2.06, 0.17]);
            wires.put(vec![tip, rocker], 0.008, self.tones.link, 0.4);
            wires.of_cylinder(i, [across(i) - 0.17, 1.90, 0.33]);
        }
        wires.loose();
        wires.chain(turned);
        let mut placed = Vec::new();
        for duck in wires.ducks() {
            self.ducks.put(&duck, &mut placed);
        }
        Now {
            parts,
            placed,
            lines: wires.lines,
            bands: Vec::new(),
        }
    }
}

pub(super) fn engine(gpu: &Gpu, grid: Grid, dark: bool) -> Turning<Engine> {
    let (yaw, pitch, room) = if grid.room.wide {
        (-0.92, 0.20, 0.98)
    } else {
        (-0.62, 0.17, 1.0)
    };
    let mut ends = vec![
        [-END - 0.78, 2.95, -0.22],
        [-END - 0.6, 2.4, -0.22],
        [-END + 0.3, 3.42, -0.22],
    ];
    for x in [-END - 0.40, END + 0.45] {
        for y in [FLOOR - 0.06, 2.95] {
            ends.extend([-0.7, 0.8].map(|z| [x, y, z]));
        }
    }
    let eye = Eye {
        at: [0., 0.2, 0.],
        fov: 0.55,
        yaw,
        pitch,
        room,
        sway: 0.13,
        reach: 3.6,
    };
    let tones = if dark { ON_BLACK } else { ON_PAPER };
    let model = Engine {
        shape: Mesh::new(gpu, &shape(&tones)),
        tones,
        ducks: ducks(gpu, dark),
    };
    let look = breaks(fit(dark, 0.6, 0., 3), 0.16, 1);
    let sun = ([-0.55, 0.62, 0.72], if dark { 0.34 } else { 0.36 });
    Turning::new(model, look, grid, eye, &ends, sun)
}
