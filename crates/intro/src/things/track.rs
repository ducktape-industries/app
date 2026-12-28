//! The way: one track, laid so that it comes back to where it began. All round it go ducks on flat cars, each ahead of a load of its
//! own.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::ducks::{Does, Ducks, Neck, stood};
use super::{Eye, Grid, Model, Now, Play, Turning, breaks, ducks, fit};
use crate::gpu::Gpu;
use crate::space::{Cut, Pose, Shape, V3, add, between, chance, cross, length, scaled, sub, unit};
use crate::stage::Mesh;

const LONG: usize = 360;
const FLOOR: f32 = -1.45;
const GAUGE: f32 = 0.15;
const PAIRS: usize = 4;
const BEHIND: f32 = 0.72;
const SPEED: f32 = 1.05;
/// The cut of a rail, from its foot round its head and back.
const RAIL: [[f32; 2]; 12] = [
    [-0.012, 0.],
    [0.012, 0.],
    [0.012, 0.006],
    [0.004, 0.010],
    [0.004, 0.040],
    [0.010, 0.046],
    [0.010, 0.060],
    [-0.010, 0.060],
    [-0.010, 0.046],
    [-0.004, 0.040],
    [-0.004, 0.010],
    [-0.012, 0.006],
];

fn laid(a: f32) -> V3 {
    [
        2.25 * a.cos() + 0.25 * (3. * a).cos(),
        0.62 * a.sin() + 0.26 * (2. * a + 0.6).sin(),
        1.45 * (2. * a).sin() + 0.2 * a.sin(),
    ]
}

/// A place on the way: where, how it lies, and which way it goes.
#[derive(Clone, Copy)]
struct Spot {
    cut: Cut,
    ahead: V3,
}

impl Spot {
    fn pose(&self) -> Pose {
        Pose::frame(self.cut.x, self.cut.y, self.ahead, self.cut.o)
    }
}

struct Way {
    spots: Vec<Spot>,
    /// How far from the start each of them is, and the whole way round at the end.
    far: Vec<f32>,
}

impl Way {
    fn new() -> Self {
        let spots: Vec<Spot> = (0..LONG)
            .map(|i| {
                let a = i as f32 / LONG as f32 * TAU;
                let o = laid(a);
                let ahead = unit(sub(laid(a + 0.01), laid(a - 0.01)));
                let bend = sub(add(laid(a + 0.03), laid(a - 0.03), 1.), scaled(o, 2.));
                let x = unit(cross(unit(add([0., 1., 0.], bend, 95.)), ahead));
                let y = cross(ahead, x);
                let cut = Cut { o, x, y };
                Spot { cut, ahead }
            })
            .collect();
        let mut far = vec![0.];
        for i in 1..=LONG {
            let step = length(sub(spots[i % LONG].cut.o, spots[i - 1].cut.o));
            far.push(far[i - 1] + step);
        }
        Self { spots, far }
    }

    fn whole(&self) -> f32 {
        self.far[LONG]
    }

    fn at(&self, far: f32) -> Spot {
        let far = far.rem_euclid(self.whole());
        let i = self.far.partition_point(|own| *own <= far).clamp(1, LONG) - 1;
        let t = (far - self.far[i]) / (self.far[i + 1] - self.far[i]);
        let (a, b) = (&self.spots[i], &self.spots[(i + 1) % LONG]);
        Spot {
            cut: Cut {
                o: between(a.cut.o, b.cut.o, t),
                x: unit(between(a.cut.x, b.cut.x, t)),
                y: unit(between(a.cut.y, b.cut.y, t)),
            },
            ahead: unit(between(a.ahead, b.ahead, t)),
        }
    }
}

pub struct Track {
    way: Way,
    shape: Mesh,
    ducks: Ducks,
}

struct Tones {
    rail: f32,
    wood: f32,
    post: f32,
    car: f32,
    load: f32,
}

fn posts(s: &mut Shape, spot: &Spot, tones: &Tones) {
    const Z: V3 = [0., 0., 1.];
    let (pose, x) = (spot.pose(), spot.cut.x);
    for side in [-1., 1.] {
        let top = pose.moved([side * 0.17, -0.04, 0.]);
        let foot = [
            top[0] + x[0] * side * 0.10,
            FLOOR,
            top[2] + x[2] * side * 0.10,
        ];
        if top[1] - FLOOR > 0.05 {
            s.of(tones.post, 0.2).bar(top, foot, [0.016; 2], Z);
        }
    }
    let ends = [-0.2, 0.2].map(|side| pose.moved([side, -0.04, 0.]));
    let top = ends[0][1].min(ends[1][1]) - 0.15;
    let mut y = FLOOR + 0.35;
    while y < top {
        let [a, b] = ends;
        let rung = ([a[0], y, a[2]], [b[0], y + 0.3, b[2]]);
        s.toned(tones.post).bar(rung.0, rung.1, [0.009; 2], Z);
        y += 0.55;
    }
}

fn load(s: &mut Shape, car: usize, tones: &Tones) {
    let which = chance(car as i32, 6);
    if which < 0.4 {
        s.of(tones.load, 0.2)
            .cuboid([0., 0.34, 0.], [0.30, 0.26, 0.44]);
    } else if which < 0.7 {
        for z in [-0.12, 0.12] {
            let (axis, up) = ([0., 0., 1.], [0., 1., 0.]);
            s.of(tones.load, 0.4)
                .ring([0., 0.33, z], axis, up, [0.07, 0.14], 0.13, 20);
        }
    } else {
        for j in 0..3u8 {
            let j = f32::from(j);
            let sides = [0.30 - j * 0.03, 0.062, 0.44 - j * 0.05];
            s.of(tones.load * (1. - j * 0.12), 0.1)
                .cuboid([0., 0.235 + j * 0.075, 0.], sides);
        }
    }
}

fn shape(way: &Way, tones: &Tones) -> Shape {
    let mut s = Shape::default();
    for side in [-1., 1.] {
        let beside: Vec<Cut> = (way.spots.iter())
            .map(|Spot { cut, .. }| Cut {
                o: add(cut.o, cut.x, side * GAUGE),
                ..*cut
            })
            .collect();
        s.of(tones.rail, 0.6).sweep(&beside, &RAIL);
    }
    let many = (way.whole() / 0.185).round() as usize;
    for i in 0..many {
        let spot = way.at(i as f32 / many as f32 * way.whole());
        let own = i as i32;
        let aside = (chance(own, 3) - 0.5) * 0.02;
        s.of(tones.wood * (0.8 + 0.4 * chance(own, 2)), 0.05)
            .cuboid_in(spot.pose(), [aside, -0.022, 0.], [0.42, 0.018, 0.026]);
        if i % 6 == 0 {
            posts(&mut s, &spot, tones);
        }
    }
    for car in 0..PAIRS * 2 {
        s.part(1 + car)
            .of(tones.car, 0.3)
            .cuboid([0., 0.165, 0.], [0.34, 0.07, 0.50]);
        for z in [-0.16, 0.16] {
            for side in [-1., 1.] {
                let (a, b) = (side * (GAUGE - 0.03), side * (GAUGE + 0.03));
                s.of(tones.car, 0.6)
                    .tube([a, 0.135, z], [b, 0.135, z], [0.058; 2], 12);
            }
        }
        if car % 2 == 1 {
            load(&mut s, car, tones);
        }
    }
    s
}

impl Model for Track {
    fn shape(&self) -> &Mesh {
        &self.shape
    }

    fn now(&self, play: &Play, time: f32) -> Now<'_> {
        let run = time * SPEED + play.push * 0.3;
        let mut parts = vec![Pose::STILL];
        let mut placed = Vec::new();
        for pair in 0..PAIRS {
            let ahead = run - pair as f32 * self.way.whole() / PAIRS as f32;
            let car = self.way.at(ahead).pose();
            parts.extend([car, self.way.at(ahead - BEHIND).pose()]);
            let own = pair as f32 * 2.;
            let seat = stood([0., 0.08, -0.02], -FRAC_PI_2, 0.92);
            let mut duck = Does::at(car.after(seat), Neck::Up);
            duck.turn = 0.7 * (time * 0.9 + own * 2.).sin();
            duck.nod = 0.06 * (time * 2.3 + own).sin();
            self.ducks.put(&duck, &mut placed);
        }
        Now {
            parts,
            placed,
            lines: Vec::new(),
            bands: Vec::new(),
        }
    }
}

pub(super) fn track(gpu: &Gpu, grid: Grid, dark: bool) -> Turning<Track> {
    let way = Way::new();
    let tones = if dark {
        Tones {
            rail: 0.95,
            wood: 0.46,
            post: 0.95,
            car: 0.5,
            load: 0.95,
        }
    } else {
        Tones {
            rail: 0.05,
            wood: 0.40,
            post: 0.16,
            car: 0.07,
            load: 0.72,
        }
    };
    let above = (way.spots.iter().step_by(12)).flat_map(|spot| {
        [-0.22, 0.22].map(|side| add(add(spot.cut.o, spot.cut.x, side), spot.cut.y, 0.75))
    });
    let below = (way.spots.iter().step_by(20)).map(|spot| [spot.cut.o[0], FLOOR, spot.cut.o[2]]);
    let ends: Vec<V3> = above.chain(below).collect();
    let (yaw, pitch, room) = if grid.room.wide {
        (0.72, 0.55, 0.94)
    } else {
        (0.42, 0.46, 0.90)
    };
    let eye = Eye {
        at: [0., -0.3, 0.],
        fov: 0.55,
        yaw,
        pitch,
        room,
        sway: 0.18,
        reach: 3.1,
    };
    let model = Track {
        shape: Mesh::new(gpu, &shape(&way, &tones)),
        way,
        ducks: ducks(gpu, dark),
    };
    let look = breaks(fit(dark, 0.6, 0., 3), 0.25, 1);
    let sun = ([-0.5, 0.75, 0.45], if dark { 0.42 } else { 0.40 });
    Turning::new(model, look, grid, eye, &ends, sun)
}
