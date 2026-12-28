//! The last roll. It pays its tape out, straight down to where the page wants it. While the page has the end in its hand it does as it
//! is told; then it goes on by itself: out, torn, and out again.

use std::f32::consts::{PI, TAU};

use super::roll::wound;
use super::{Grid, Play, Room, Thing, edge, rolls};
use crate::gpu::Gpu;
use crate::seen::Look;
use crate::space::{Coat, Pose, V3, cross, scaled, smooth, unit};
use crate::stage::{Band, Mesh, Placed, Rung, Scene, Sun, View};

const HALF: f32 = 0.18;
/// What is left hanging after a tear, and how long it takes from one tear to the next.
const STUB: f32 = 0.42;
const EACH: f32 = 3.4;
/// How fast it falls, in units over a second and a second.
const PULLS: f32 = 9.;
const LAYER: f32 = 1.012;
const FOV: f32 = 0.16;
/// How far down the figure the roll turns, and how much room over it is its own, in units: a low figure has it further down.
const AXIS: f32 = 0.42;
const AXIS_WIDE: f32 = 0.36;
const OVER: f32 = 1.08;

impl Room {
    /// How many points a unit is, for the tape to be as wide as it should.
    fn unit(&self) -> f32 {
        self.tape[1] / (2. * HALF)
    }

    fn axis(&self) -> f32 {
        let own = if self.wide { AXIS_WIDE } else { AXIS };
        own.max(OVER * self.unit() / self.size[1])
    }

    /// How far the tape hangs from its roll to the figure's foot, and how much of it is left after a tear.
    pub fn tape_hangs(&self) -> [f32; 2] {
        [self.size[1] * (1. - self.axis()), STUB * self.unit()]
    }

    /// How far a piece has fallen so many seconds after it was torn off.
    pub fn tape_falls(&self, torn: f32) -> f32 {
        torn * torn * PULLS * self.unit()
    }
}

/// The end of the tape while the page holds it: how far out it is, in points, and for how long it has been torn off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    pub long: f32,
    pub torn: f32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Paid {
    fed: f32,
    pushed: f32,
    held: Option<Hand>,
    was: Option<f32>,
    began: f32,
    torn_before: bool,
}

impl Paid {
    /// For how long the tape has been torn off. What the page tore goes on falling once it lets go.
    fn alone(&mut self, hand: Option<Hand>, t: f32) -> f32 {
        if let (None, Some(held)) = (hand, self.held) {
            self.began = t - held.torn;
            self.torn_before = true;
        }
        let since = (t - self.began).max(0.);
        match hand {
            Some(hand) => hand.torn,
            None => {
                self.torn_before |= since >= EACH;
                since % EACH
            }
        }
    }
}

pub struct Pay {
    shape: Mesh,
    look: Look,
    dark: bool,
    view: View,
    /// How many points a unit is.
    unit: f32,
    /// How far aside the strip goes, how far down the figure's foot is, and how far down it hangs.
    goal: f32,
    along: f32,
    floor: f32,
}

impl Pay {
    pub(super) fn new(gpu: &Gpu, grid: Grid, dark: bool) -> Self {
        let (room, unit) = (grid.room, grid.room.unit());
        let ([middle, _], [w, h]) = (room.tape, room.size);
        let aside = if room.wide { 96. } else { 128. };
        let (x, y) = (middle - aside, h * room.axis());
        let at = [(w / 2. - x) / unit, (y - h / 2.) / unit, 0.];
        let far = h / unit / 2. / (FOV / 2.).tan();
        let along = (h - y) / unit;
        Self {
            shape: Mesh::new(gpu, &wound(dark, HALF)),
            look: rolls(dark),
            dark,
            unit,
            view: View {
                from: [at[0], at[1], far],
                at,
                fov: FOV,
                shift: [0.; 2],
            },
            goal: (middle - x) / unit,
            along,
            floor: along + 0.25,
        }
    }

    /// What hangs from the roll between two lengths of it, all of it fallen by `drop`.
    fn strip(&self, roll: &Pose, [from, to]: [f32; 2], free: f32, t: f32, drop: f32) -> Vec<Rung> {
        let (out, axis) = (roll.turned([1., 0., 0.]), roll.turned([0., 0., -1.]));
        (0..=26u8)
            .map(|i| {
                let part = f32::from(i) / 26.;
                let s = from + (to - from) * part;
                let k = smooth(s, 0.05, self.along * 0.86);
                let turn = (PI * k).sin() * 0.5;
                let loose = free * s / self.along;
                let wags =
                    loose * s / self.along * (0.16 * (t * 3.1 + s).sin() + 0.07 * (t * 7.7).sin());
                let v = unit([axis[0] + (1. - axis[0]) * k, turn * 0.2, axis[2] * (1. - k)]);
                let at = [
                    out[0] * LAYER * (1. - k) + self.goal * k + wags,
                    -s - drop - drop * 0.1 * part,
                    out[2] * LAYER * (1. - k) + 0.25 * k + loose * 0.3 * (t * 2.3 + s * 2.).sin(),
                ];
                Rung {
                    at,
                    half: scaled(v, HALF),
                    way: unit(cross(v, [0., 1., 0.])),
                }
            })
            .collect()
    }
}

impl Thing for Pay {
    fn look(&self) -> &Look {
        &self.look
    }

    fn scene(&mut self, play: &mut Play, t: f32) -> Scene<'_> {
        let speed = (self.floor - STUB) / (EACH - 0.5);
        let hand = play.hand.map(|hand| Hand {
            long: hand.long / self.unit,
            ..hand
        });
        let (push, yaw) = (play.push, play.yaw);
        let paid = &mut play.paid;
        let since = paid.alone(hand, t);
        let held = hand.filter(|hand| hand.torn <= 0.);
        let long = held.map_or(STUB + speed * since, |hand| hand.long);
        let long = long.min(self.floor);
        let step = paid.was.map_or(0., |was| (t - was).clamp(0., 0.2));
        paid.fed += match held {
            Some(hand) => (hand.long - paid.held.map_or(0., |was| was.long)).max(0.),
            None => step * speed,
        };
        paid.fed += (push - paid.pushed) * 0.4;
        paid.pushed = push;
        paid.held = hand;
        paid.was = Some(t);

        let phi = 0.95 + yaw + 0.05 * (t * 0.7).sin();
        let out = [-phi.cos(), 0., phi.sin()];
        let axis: V3 = [phi.sin(), 0., phi.cos()];
        let roll = Pose::frame(out, [0., 1., 0.], scaled(axis, -1.), [0.; 3]);
        let coat = Coat {
            tone: if self.dark { 0.86 } else { 0.16 },
            gloss: 0.3,
        };
        let wound_on = (0..=14u8).map(|i| {
            let (y, x) = ((1. - f32::from(i) / 14.) * PI * 0.6).sin_cos();
            Rung {
                at: roll.moved([x * LAYER, y * LAYER, 0.]),
                half: scaled(axis, HALF),
                way: roll.turned([x, y, 0.]),
            }
        });
        let free = if held.is_some() { 0. } else { 1. };
        let hangs = self.strip(&roll, [0., long], free, t, 0.);
        let whole = wound_on.chain(hangs.into_iter().skip(1)).collect();
        let mut bands = vec![Band { at: whole, coat }];
        let drop = PULLS * since * since;
        let falls = since > 0. && STUB + drop < self.floor;
        if falls && (hand.is_some() || paid.torn_before) {
            bands.push(Band {
                at: self.strip(&roll, [STUB, self.floor], 0.4, t, drop),
                coat,
            });
        }
        let turned = roll.after(Pose::turn([0., 0., 1.], -(paid.fed % TAU)));
        Scene {
            placed: vec![Placed {
                shape: &self.shape,
                parts: vec![Pose::STILL, turned],
            }],
            lines: Vec::new(),
            bands,
            water: None,
            view: self.view,
            sun: Sun {
                way: [0.35, 0.62, 0.85],
                fill: if self.dark { 0.24 } else { 0.42 },
                edge: edge(self.dark),
                reach: 3.2,
                middle: [0., -0.4, 0.],
            },
        }
    }

    fn moved(&self, play: &mut Play, [x, _]: [f32; 2]) {
        play.yaw = (play.yaw + x * 0.006).clamp(-0.6, 0.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_torn_off_goes_on_falling_once_the_page_lets_go() {
        let mut paid = Paid::default();
        let torn = Hand {
            long: 9.,
            torn: 0.5,
        };
        assert_eq!(paid.alone(Some(torn), 10.), 0.5);
        paid.held = Some(torn);
        assert_eq!(paid.alone(None, 10.), 0.5);
        paid.held = None;
        assert_eq!(paid.alone(None, 10.25), 0.75);
        assert!(paid.torn_before);
    }
}
