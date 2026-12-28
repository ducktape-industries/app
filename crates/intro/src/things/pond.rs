//! The pond: a black hill, water let into it, and the ducks who live there. They walk, swim, fly round and sleep, and one stands and
//! beats its wings. One that is touched jumps.

use std::f32::consts::{PI, TAU};

use super::ducks::{Does, Ducks, Neck, WHITE};
use super::{Grid, Play, Thing, about};
use crate::gpu::Gpu;
use crate::kinds::{BARE, Fit};
use crate::seen::Look;
use crate::space::{Pose, Shape, V3, add, smooth, unit};
use crate::stage::{Lens, Mesh, Placed, Scene, Sun, Swimmer, View, Water};

const MIDDLE: [f32; 2] = [5.0, -1.2];
const OUT: [f32; 2] = [4.75, 4.7];
const ROUND: usize = 96;
const JUMPS_FOR: f32 = 0.7;

/// What one of them does all day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Habit {
    Sleeps,
    Grazes,
    Beats,
    Walks,
    Follows,
    Stands,
    Swims,
    Dabbles,
    Flies,
}

#[derive(Clone, Copy, Debug)]
enum Place {
    Stays {
        at: [f32; 2],
        yaw: f32,
    },
    /// Round and round, from an angle on.
    Goes {
        o: [f32; 2],
        r: [f32; 2],
        from: f32,
        pace: f32,
    },
}

#[derive(Clone, Copy, Debug)]
struct Duck {
    habit: Habit,
    place: Place,
    size: f32,
}

const fn stays(habit: Habit, at: [f32; 2], yaw: f32, size: f32) -> Duck {
    Duck {
        habit,
        place: Place::Stays { at, yaw },
        size,
    }
}

const fn goes(habit: Habit, [o, r]: [[f32; 2]; 2], from: f32, pace: f32, size: f32) -> Duck {
    Duck {
        habit,
        place: Place::Goes { o, r, from, pace },
        size,
    }
}

const NEAR: [[f32; 2]; 2] = [[-1.6, 0.55], [2.35, 0.62]];
const FAR: [[f32; 2]; 2] = [[-1.4, -4.6], [2.6, 0.9]];
const SKY: [[f32; 2]; 2] = [[1.0, -3.2], [4.4, 3.4]];
const FLOCK: [Duck; 19] = [
    stays(Habit::Sleeps, [-0.70, 2.15], 0.10, 1.),
    stays(Habit::Grazes, [0.62, 1.72], -0.25, 1.),
    stays(Habit::Beats, [-1.02, 0.25], -1.05, 1.),
    goes(Habit::Walks, NEAR, 1.10, 0.20, 1.),
    goes(Habit::Follows, NEAR, 1.4128, 0.20, 0.44),
    goes(Habit::Follows, NEAR, 1.5968, 0.20, 0.44),
    goes(Habit::Follows, NEAR, 1.7808, 0.20, 0.44),
    goes(Habit::Walks, FAR, 2.2, 0.13, 1.),
    goes(Habit::Walks, FAR, 2.75, 0.13, 0.95),
    goes(Habit::Walks, FAR, 0.4, 0.13, 1.),
    stays(Habit::Grazes, [0.15, -5.6], 0.5, 1.),
    stays(Habit::Stands, [-2.2, -2.2], 0.3, 1.),
    stays(Habit::Stands, [-0.75, -2.6], 0.05, 0.96),
    goes(Habit::Swims, [[2.75, 1.05], [0.85, 0.55]], 2.6, 0.30, 1.),
    goes(Habit::Swims, [[3.2, -1.3], [1.75, 0.85]], 2.4, 0.24, 1.),
    goes(Habit::Swims, [[3.9, -2.8], [2.3, 1.1]], 3.6, 0.20, 1.),
    stays(Habit::Dabbles, [1.55, -2.35], 0.6, 1.),
    goes(Habit::Flies, SKY, 2.0, 0.62, 1.),
    goes(Habit::Flies, SKY, 1.55, 0.62, 1.),
];

/// When each of them was last touched.
#[derive(Clone, Debug)]
pub(super) struct Startled([Option<f32>; FLOCK.len()]);

impl Default for Startled {
    fn default() -> Self {
        Self([None; FLOCK.len()])
    }
}

/// The water's edge.
fn rim(a: f32) -> [f32; 2] {
    [
        MIDDLE[0] + OUT[0] * a.cos() + 0.25 * (3. * a).cos(),
        MIDDLE[1] + OUT[1] * a.sin() + 0.18 * (2. * a).sin(),
    ]
}

/// How high the ground is so far from the water.
fn high(off: f32) -> f32 {
    if off <= 0. {
        return 0.;
    }
    let beyond = (off - 2.5).max(0.);
    0.10 * smooth(off, 0., 0.35) + 0.30 * smooth(off, 0.2, 5.) - 0.0105 * beyond * beyond
}

fn hill([x, z]: [f32; 2]) -> f32 {
    let from = [x - MIDDLE[0], z - MIDDLE[1]];
    let edge = rim((from[1] / OUT[1]).atan2(from[0] / OUT[0]));
    let water = (edge[0] - MIDDLE[0]).hypot(edge[1] - MIDDLE[1]);
    high(from[0].hypot(from[1]) - water)
}

fn land() -> Shape {
    const RINGS: [f32; 20] = [
        0., 0.05, 0.13, 0.25, 0.45, 0.75, 1.15, 1.7, 2.4, 3.2, 4.1, 5.1, 6.2, 7.4, 8.7, 10.1, 11.6,
        13.2, 15., 17.,
    ];
    let corner = |i: usize, off: f32| {
        let [x, z] = rim(i as f32 / ROUND as f32 * TAU);
        let (x, z) = (x - MIDDLE[0], z - MIDDLE[1]);
        let long = x.hypot(z);
        let k = (long + off) / long;
        let on = [MIDDLE[0] + x * k, MIDDLE[1] + z * k];
        let under = if off == 0. { 0.03 } else { 0. };
        let e = 0.05;
        let way = [
            hill([on[0] - e, on[1]]) - hill([on[0] + e, on[1]]),
            2. * e,
            hill([on[0], on[1] - e]) - hill([on[0], on[1] + e]),
        ];
        ([on[0], high(off) - under, on[1]], unit(way))
    };
    let mut s = Shape::default();
    for ends in RINGS.windows(2) {
        let [near, far] = [ends[0], ends[1]];
        let pale = far <= 1.15 || near >= 4.1;
        s.of(if pale { 0.15 } else { 0.01 }, 0.);
        for i in 0..ROUND {
            s.quad([
                corner(i, near),
                corner(i + 1, near),
                corner(i + 1, far),
                corner(i, far),
            ]);
        }
    }
    s
}

fn lake() -> Shape {
    let mut s = Shape::default();
    s.of(0.03, 0.025);
    let on = |[x, z]: [f32; 2]| [x, 0., z];
    for i in 0..ROUND {
        let [a, b] = [i, i + 1].map(|i| on(rim(i as f32 / ROUND as f32 * TAU)));
        s.triangle([on(MIDDLE), a, b], [0., 1., 0.]);
    }
    s
}

/// One of them at a moment.
struct Seen {
    at: V3,
    yaw: f32,
    does: Does,
}

fn doing(i: usize, duck: &Duck, touched: Option<f32>, t: f32) -> Seen {
    let n = i as f32;
    let size = duck.size;
    let since = touched.map_or(f32::MAX, |touched| t - touched);
    let jumps = if (0. ..JUMPS_FOR).contains(&since) {
        (since / JUMPS_FOR * PI).sin()
    } else {
        0.
    };
    let own = (t + n * 1.31) % (4.2 + n * 0.37 % 2.1);
    let there_and_back = |from: [f32; 2], to: [f32; 2]| {
        smooth(own, from[0], from[1]) * (1. - smooth(own, to[0], to[1]))
    };
    let looks =
        0.5 * there_and_back([0.2, 0.6], [1.6, 1.9]) - 0.6 * there_and_back([2.4, 2.7], [3.4, 3.8]);
    let walks = matches!(duck.habit, Habit::Walks | Habit::Follows);
    let ([x, z], yaw, step) = match duck.place {
        Place::Stays { at, yaw } => (at, yaw, 0.),
        Place::Goes { o, r, from, pace } => {
            let c = pace * t;
            let fits_and_starts = 0.10 * (c * 6.3).sin() + 0.05 * (c * 12.6 + 1.).sin();
            let run = if walks { c + fits_and_starts } else { c };
            let on = |a: f32| [o[0] + r[0] * a.cos(), o[1] + r[1] * a.sin()];
            let (p, q) = (on(from - run), on(from - run + 0.02));
            let yaw = (p[1] - q[1]).atan2(q[0] - p[0]) + PI;
            (p, yaw, run * (r[0] + r[1]) / 2. * 5.2 / size)
        }
    };
    let mut does = Does::at(Pose::STILL, Neck::Up);
    does.turn = looks;
    let (mut lift, mut roll, mut pitch) = (0., 0., 0.);
    let mut ground = hill([x, z]);
    match duck.habit {
        Habit::Walks | Habit::Follows => {
            does.legs = Some([0.55 * step.sin(), -0.55 * step.sin()]);
            does.nod = 0.09 * (step * 2.).sin();
            does.turn *= 0.5;
            roll = 0.07 * step.sin();
            lift = 0.014 * step.cos().abs();
        }
        Habit::Stands => does.legs = Some([0.05, -0.12]),
        Habit::Grazes => {
            let pecks = if own < 2.2 {
                0.16 * (t * 5.2 + n).sin().max(0.)
            } else {
                0.
            };
            does.legs = Some([0.05, -0.12]);
            does.neck = Neck::Down;
            does.nod = pecks - 0.30 * there_and_back([2.6, 2.9], [3.6, 3.9]);
            does.turn = 0.25 * (t * 0.8 + n).sin();
        }
        Habit::Sleeps => {
            does.neck = Neck::Tucked;
            does.turn = 0.;
            lift = -0.155 + 0.008 * (t * 1.7).sin();
        }
        Habit::Beats => {
            let hard = 0.25 + 0.75 * there_and_back([0.3, 0.6], [3.2, 3.5]);
            does.legs = Some([0.1, -0.1]);
            does.neck = Neck::Swim;
            does.nod = -0.35;
            does.spread = 0.72;
            does.hip = 0.05;
            does.wings = Some([
                0.45 + 0.62 * (t * 9.).sin() * hard,
                0.35 + 0.55 * (t * 9. - 1.).sin() * hard,
            ]);
            pitch = 0.62;
            lift = 0.05;
        }
        Habit::Swims | Habit::Dabbles => {
            does.neck = Neck::Swim;
            lift = -0.235 + 0.012 * (t * 2.2 + n).sin();
            roll = 0.03 * (t * 1.7 + n).sin();
            ground = 0.;
            if duck.habit == Habit::Dabbles {
                let under = there_and_back([0.4, 1.0], [3.6, 4.1]);
                pitch = -1.42 * under + 0.05 * under * (t * 7.).sin();
                lift = -0.235 + 0.10 * under;
                let kicks = 0.5 * (t * 8.).sin();
                does.legs = (under > 0.5).then_some([1.9 + kicks, 1.9 - kicks]);
            }
        }
        Habit::Flies => {
            does.neck = Neck::Ahead;
            does.wings = Some([
                0.36 + 0.62 * (t * 9. + n).sin(),
                0.10 + 0.50 * (t * 9. + n - 1.1).sin(),
            ]);
            if let Place::Goes { from, pace, .. } = duck.place {
                ground = 1.06 + 0.5 * (from - pace * t + 0.8).sin();
            }
            roll = -0.42;
            pitch = 0.10;
        }
    }
    if jumps > 0. {
        lift += 0.32 * jumps;
        let folded = does.wings.is_none() && duck.habit != Habit::Follows;
        if folded {
            does.wings = Some([
                0.4 + 0.8 * (since * 38.).sin(),
                0.2 + 0.6 * (since * 38. - 1.).sin(),
            ]);
        }
    }
    let at = [x, ground + lift * size, z];
    let turned = Pose::turn([0., 1., 0.], yaw);
    let beats = duck.habit == Habit::Beats;
    let about = [0., if beats { 0.22 } else { 0.36 }, 0.];
    does.stand = (Pose::at(at).after(turned))
        .after(Pose::sized([size; 3]))
        .after(Pose::turn_about([1., 0., 0.], roll, [0., 0.3, 0.]))
        .after(Pose::turn_about([0., 0., 1.], pitch, about));
    does.feet = if beats {
        Pose::at(add(at, [0., 1., 0.], -0.05)).after(turned)
    } else {
        does.stand
    };
    Seen { at, yaw, does }
}

pub struct Pond {
    look: Look,
    grid: Grid,
    land: Mesh,
    lake: Mesh,
    ducks: Ducks,
    /// Where each of them was last seen, and how large, in points.
    spotted: Vec<[f32; 3]>,
}

impl Pond {
    pub(super) fn new(gpu: &Gpu, grid: Grid, dark: bool) -> Self {
        let steps: &[(f32, u8)] = if dark {
            &[(0.055, 1), (0.24, 3), (0.50, 6)]
        } else {
            &[(-1., 2), (0.52, 3), (0.76, 4), (0.945, BARE)]
        };
        let fit = Fit {
            range: [0.02, 0.92],
            steps,
            crisp: 0.,
            soft: 1.,
            least: 4,
            dark,
            whole: !dark,
        };
        Self {
            look: Look {
                fit,
                ghosts: if dark { [3, 1] } else { [4, 5] },
                every: 3,
                leaves: Some(0.42),
                gap: 0.36,
                wide: 2,
                page: if dark { 0 } else { BARE },
            },
            grid,
            land: Mesh::new(gpu, &land()),
            lake: Mesh::new(gpu, &lake()),
            ducks: Ducks::new(gpu, WHITE),
            spotted: Vec::new(),
        }
    }

    fn view(&self, play: &Play, t: f32) -> View {
        let (at, pitch, far, fov) = if self.grid.room.wide {
            ([0.40, 0.66, -0.45], 0.34, 9.2, 0.62)
        } else {
            ([0.22, 0.34, -0.7], 0.27, 8.3, 0.50)
        };
        let yaw = 0.02 + play.yaw + 0.10 * (t * 0.33).sin();
        let pitch = pitch + play.pitch + 0.02 * (t * 0.27).sin();
        View {
            from: add(at, about(yaw, pitch), far),
            at,
            fov,
            shift: [0.; 2],
        }
    }
}

impl Thing for Pond {
    fn look(&self) -> &Look {
        &self.look
    }

    fn scene(&mut self, play: &mut Play, t: f32) -> Scene<'_> {
        let view = self.view(play, t);
        let (cols, rows) = (self.grid.cols as f32, self.grid.rows as f32);
        let lens = Lens::new(&view, cols, rows);
        let mut placed = vec![Placed::whole(&self.land, Pose::STILL)];
        let mut swimmers = Vec::new();
        let (mut first, mut last) = (None, 0);
        self.spotted.clear();
        for (i, duck) in FLOCK.iter().enumerate() {
            let Seen { at, yaw, does } = doing(i, duck, play.startled.0[i], t);
            let from = placed.len();
            if duck.habit == Habit::Follows {
                self.ducks.put_chick(&does, &mut placed);
            } else {
                self.ducks.put(&does, &mut placed);
            }
            if matches!(duck.habit, Habit::Swims | Habit::Dabbles) {
                first.get_or_insert(from);
                last = placed.len();
                swimmers.push(Swimmer {
                    at: [at[0], at[2]],
                    way: [yaw.cos(), -yaw.sin()],
                });
            }
            let [x, y, away] = lens.seen(add(at, [0., 1., 0.], 0.45 * duck.size));
            let size = duck.size * rows / view.fov;
            let points = away * self.grid.fine;
            self.spotted.push([x, y, size].map(|side| side / points));
        }
        Scene {
            placed,
            lines: Vec::new(),
            bands: Vec::new(),
            water: Some(Water {
                shape: &self.lake,
                mirrors: first.unwrap_or(last)..last,
                swimmers,
                time: t,
                thick: 0.62,
            }),
            view,
            sun: Sun {
                way: [-0.62, 0.78, 0.42],
                fill: 0.30,
                edge: 0.,
                reach: 9.,
                middle: [0.6, 0., -1.5],
            },
        }
    }

    fn moved(&self, play: &mut Play, [x, y]: [f32; 2]) {
        play.yaw -= x * 0.007;
        play.pitch = (play.pitch + y * 0.005).clamp(-0.16, 0.8);
    }

    fn touched(&self, play: &mut Play, [x, y]: [f32; 2], time: f32) {
        const NEAR: f32 = 46.;
        let far = |[a, b, size]: &[f32; 3]| (x - a).hypot(y - b) * 40. / size.max(18.);
        let nearest = (self.spotted.iter().map(far).enumerate())
            .filter(|(_, far)| *far < NEAR)
            .min_by(|(_, a), (_, b)| a.total_cmp(b));
        if let Some((i, _)) = nearest {
            play.startled.0[i] = Some(time);
        }
    }
}
