//! The app's drawings: small shapes in characters, each a cloud of points sampled once (`figure/shapes.rs`). A frame
//! turns the points, keeps the nearest in each cell of the grid and shades it by how its surface faces the light
//! (donut.c's way): some forty thousand points, twice that while one figure becomes another.

use std::f32::consts::TAU;
use std::sync::OnceLock;
use std::time::Duration;

mod shapes;

pub(super) const RAMP: [char; 12] = [' ', '.', '·', ':', ';', '-', '=', '+', '*', '#', '%', '@'];
pub(super) const COLS: usize = 69;
pub(super) const ROWS: usize = 45;
pub(super) const SIZE: f32 = 11. / 1.5;
pub(super) const ADVANCE: f32 = 7.1 / 1.5;
pub(super) const GLYPH: f32 = ADVANCE / 0.6;
const UPPER_LEFT_FRONT_LIGHT: [f32; 3] = [-0.55, -0.6, -0.58];
const GRID_HALF_WIDTH: f32 = 1.25;
const TAPE_STEP: u8 = 10;
const RIPPLES: f32 = 12.5;
const RIPPLE_HIGH: f32 = 0.084;
const SCATTERED: f32 = 0.27;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Figure {
    Roll,
    Ring,
    Card,
    Pair,
    Computer,
    Pond,
    Duck,
    DuckAndOne,
    DuckAndTwo,
    DuckAndThree,
    Room,
    Message,
}

const FIGURES: usize = Figure::Message as usize + 1;

/// What a point belongs to, which says how it moves and what it is painted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Body,
    Tape,
    Moon,
    Water,
}

#[derive(Clone, Copy)]
struct Dot {
    at: [f32; 3],
    normal: [f32; 3],
    tone: f32,
    gloss: f32,
    part: Part,
}

/// One cell of the grid: its step of the ramp, 0 where nothing is seen, and whether that is the duck's tape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) step: u8,
    pub(super) tape: bool,
}

const TUMBLE: [f32; 3] = [0.61, 0.93, 0.29];

impl Figure {
    pub(super) fn followed(by: usize) -> Self {
        match by {
            0 => Self::Duck,
            1 => Self::DuckAndOne,
            2 => Self::DuckAndTwo,
            _ => Self::DuckAndThree,
        }
    }

    fn dots(self) -> &'static [Dot] {
        static DOTS: [OnceLock<Vec<Dot>>; FIGURES] = [const { OnceLock::new() }; FIGURES];
        DOTS[self as usize].get_or_init(|| {
            so_that_near_points_flow_to_near_ones(match self {
                Self::Roll => shapes::roll(),
                Self::Ring => shapes::torus(0.78, 0.28),
                Self::Card => shapes::card(),
                Self::Pair => shapes::pair(),
                Self::Computer => shapes::computer(),
                Self::Pond => shapes::pond(),
                Self::Duck => shapes::duck(),
                Self::DuckAndOne => shapes::ducks(1),
                Self::DuckAndTwo => shapes::ducks(2),
                Self::DuckAndThree => shapes::ducks(3),
                Self::Room => shapes::room(),
                Self::Message => shapes::message(),
            })
        })
    }

    fn shows_its_front(self, t: f32) -> Option<Rotation> {
        let sway = (0.95 * t).sin();
        match self {
            Self::Roll | Self::Ring | Self::Card | Self::Pair => None,
            Self::Computer => Some(rotation(0.42, 0.6 * sway, 0.)),
            Self::Pond => Some(rotation(0.72, 0., 0.)),
            Self::Duck => Some(rotation(0., 0.75 * sway, 0.)),
            Self::DuckAndOne | Self::DuckAndTwo | Self::DuckAndThree => {
                Some(rotation(0., 0.3 * sway, 0.))
            }
            Self::Room => Some(rotation(0.1, 0.7 * sway, 0.)),
            Self::Message => Some(rotation(0., 0.55 * sway, 0.)),
        }
    }
}

fn so_that_near_points_flow_to_near_ones(dots: Vec<Dot>) -> Vec<Dot> {
    let height = |(i, dot): (usize, Dot)| (dot.at[1] + 0.2 * scattered(i)[1], dot);
    let mut dots: Vec<(f32, Dot)> = dots.into_iter().enumerate().map(height).collect();
    dots.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    dots.into_iter().map(|(_, dot)| dot).collect()
}

fn scattered(i: usize) -> [f32; 3] {
    [0x9e37_79b1, 0x85eb_ca77, 0xc2b2_ae3d].map(|odd: u32| {
        let mixed = (i as u32 + 1).wrapping_mul(odd);
        let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d);
        (mixed ^ (mixed >> 13)) as f32 / u32::MAX as f32 * 2. - 1.
    })
}

/// A figure as it stands: which way it is turned, and how long it has moved since it came.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stance {
    pub(super) figure: Figure,
    pub(super) turn: Rotation,
    pub(super) clock: Duration,
}

struct Look {
    normal: [f32; 3],
    tone: f32,
    gloss: f32,
    tape: bool,
}

impl Stance {
    pub(super) fn of(figure: Figure) -> Self {
        Self {
            figure,
            turn: figure
                .shows_its_front(0.)
                .unwrap_or(rotation(0.4, 0.7, 0.25)),
            clock: Duration::ZERO,
        }
    }

    pub(super) fn turns_on(&mut self, dt: f32, fling: [f32; 2], own: f32) {
        let flung = |tumble: [f32; 3]| {
            let [x, y, z] = tumble.map(|rate| rate * own * dt);
            rotation(x + fling[0] * dt, y + fling[1] * dt, z)
        };
        self.turn = match self.figure.shows_its_front(self.clock.as_secs_f32()) {
            None => self.turn.then(flung(TUMBLE)),
            Some(front) => self.turn.then(flung([0.; 3])).toward(front, own),
        };
    }

    fn at(&self, dot: &Dot) -> [f32; 3] {
        match dot.part {
            Part::Body | Part::Tape => self.turn.apply(dot.at),
            Part::Moon => {
                let orbit = TAU * self.clock.as_secs_f32() / 5.;
                let moon = [0.95 * orbit.cos(), 0., 0.95 * orbit.sin()];
                add(dot.at, rotation(0.5, 0., 0.).apply(moon))
            }
            Part::Water => {
                let [x, _, z] = dot.at;
                let high = RIPPLE_HIGH * self.ripple(x.hypot(z)).cos();
                self.turn.apply([x, high, z])
            }
        }
    }

    fn look(&self, dot: &Dot) -> Look {
        let normal = match dot.part {
            Part::Body | Part::Tape => self.turn.apply(dot.normal),
            Part::Moon => dot.normal,
            Part::Water => {
                let [x, _, z] = dot.at;
                let out = x.hypot(z).max(f32::EPSILON);
                let slope = RIPPLE_HIGH * RIPPLES * self.ripple(out).sin();
                let up = unit([slope * x / out, -1., slope * z / out]);
                self.turn.apply(up)
            }
        };
        Look {
            normal,
            tone: dot.tone,
            gloss: dot.gloss,
            tape: dot.part == Part::Tape,
        }
    }

    fn ripple(&self, out: f32) -> f32 {
        out * RIPPLES - 5. * self.clock.as_secs_f32()
    }

    pub(super) fn cells(&self) -> Vec<Cell> {
        let dots = self.figure.dots();
        seen(dots.len(), |i| self.at(&dots[i]), |i| self.look(&dots[i]))
    }

    pub(super) fn cells_out_of(&self, was: &Stance, share: f32) -> Vec<Cell> {
        let (old, new) = (was.figure.dots(), self.figure.dots());
        let count = old.len().max(new.len());
        let from = |i: usize| &old[i * old.len() / count];
        let to = |i: usize| &new[i * new.len() / count];
        let between = |from: f32, to: f32| from * (1. - share) + to * share;
        let apart = SCATTERED * 4. * share * (1. - share);
        let at = |i: usize| {
            let (from, to, off) = (was.at(from(i)), self.at(to(i)), scattered(i));
            [0, 1, 2].map(|axis| between(from[axis], to[axis]) + apart * off[axis])
        };
        let look = |i: usize| {
            let (from, to) = (was.look(from(i)), self.look(to(i)));
            Look {
                normal: [0, 1, 2].map(|axis| between(from.normal[axis], to.normal[axis])),
                tone: between(from.tone, to.tone),
                gloss: between(from.gloss, to.gloss),
                tape: if share < 0.5 { from.tape } else { to.tape },
            }
        };
        seen(count, at, look)
    }
}

fn cell_at(x: f32, y: f32) -> Option<usize> {
    let wide = GRID_HALF_WIDTH / (COLS as f32 / 2.);
    let high = wide * SIZE / ADVANCE;
    let within = |at: f32, many: usize| (0. ..many as f32).contains(&at).then_some(at as usize);
    let col = within(x / wide + COLS as f32 / 2., COLS)?;
    let row = within(y / high + ROWS as f32 / 2., ROWS)?;
    Some(row * COLS + col)
}

fn seen(count: usize, at: impl Fn(usize) -> [f32; 3], look: impl Fn(usize) -> Look) -> Vec<Cell> {
    let light = unit(UPPER_LEFT_FRONT_LIGHT);
    let half = unit([light[0], light[1], light[2] - 1.]);
    let mut depth = [f32::INFINITY; COLS * ROWS];
    let mut nearest = [None; COLS * ROWS];
    for i in 0..count {
        let [x, y, z] = at(i);
        let Some(cell) = cell_at(x, y) else {
            continue;
        };
        if z < depth[cell] {
            depth[cell] = z;
            nearest[cell] = Some(i as u32);
        }
    }
    let shaded = |i: u32| {
        let look = look(i as usize);
        let normal = match look.normal[2] > 0. {
            true => look.normal.map(|v| -v),
            false => look.normal,
        };
        let diffuse = dot3(normal, light).max(0.);
        let shine = dot3(normal, half).max(0.).powi(24);
        let rim = (1. + normal[2]).clamp(0., 1.).powi(3);
        let lum = ((0.18 + 0.68 * diffuse + look.gloss * shine + 0.22 * rim) * look.tone)
            .clamp(0., 1.)
            .powf(1.15);
        let step = ((lum * (RAMP.len() - 1) as f32).round() as u8).clamp(1, 11);
        Cell {
            step: if look.tape { TAPE_STEP } else { step },
            tape: look.tape,
        }
    };
    let cells = nearest.iter().map(|i| i.map_or(Cell::default(), shaded));
    cells.collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rotation([[f32; 3]; 3]);

pub(super) fn rotation(ax: f32, ay: f32, az: f32) -> Rotation {
    let (cx, sx) = (ax.cos(), ax.sin());
    let (cy, sy) = (ay.cos(), ay.sin());
    let (cz, sz) = (az.cos(), az.sin());
    let x = [[1., 0., 0.], [0., cx, -sx], [0., sx, cx]];
    let y = [[cy, 0., sy], [0., 1., 0.], [-sy, 0., cy]];
    let z = [[cz, -sz, 0.], [sz, cz, 0.], [0., 0., 1.]];
    Rotation(mul(z, mul(y, x)))
}

impl Rotation {
    fn apply(self, v: [f32; 3]) -> [f32; 3] {
        self.0.map(|row| dot3(row, v))
    }

    pub(super) fn then(self, step: Rotation) -> Rotation {
        Self::square(mul(step.0, self.0))
    }

    fn toward(self, to: Rotation, share: f32) -> Rotation {
        let between = |i: usize, j: usize| self.0[i][j] * (1. - share) + to.0[i][j] * share;
        Self::square(std::array::from_fn(|i| {
            std::array::from_fn(|j| between(i, j))
        }))
    }

    fn square([x, y, _]: [[f32; 3]; 3]) -> Rotation {
        let x = unit(x);
        let y = unit(add(y, x.map(|v| -v * dot3(x, y))));
        let z = [
            x[1] * y[2] - x[2] * y[1],
            x[2] * y[0] - x[0] * y[2],
            x[0] * y[1] - x[1] * y[0],
        ];
        Rotation([x, y, z])
    }
}

fn mul(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let n = dot3(v, v).sqrt().max(f32::EPSILON);
    v.map(|x| x / n)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Figure; FIGURES] = [
        Figure::Roll,
        Figure::Ring,
        Figure::Card,
        Figure::Pair,
        Figure::Computer,
        Figure::Pond,
        Figure::Duck,
        Figure::DuckAndOne,
        Figure::DuckAndTwo,
        Figure::DuckAndThree,
        Figure::Room,
        Figure::Message,
    ];

    fn inked(cells: &[Cell]) -> usize {
        cells.iter().filter(|cell| cell.step > 0).count()
    }

    fn moves_on(stance: &mut Stance) {
        let third = Duration::from_millis(333);
        stance.clock += third;
        stance.turns_on(third.as_secs_f32(), [0., 0.], 1.);
    }

    #[test]
    fn every_figure_moves_inside_its_box() {
        for figure in ALL {
            let mut stance = Stance::of(figure);
            let (mut last, mut before) = (stance.cells(), Vec::new());
            for n in 1..90 {
                moves_on(&mut stance);
                let cells = stance.cells();
                assert_eq!(cells.len(), COLS * ROWS);
                assert!(cells.iter().all(|cell| (cell.step as usize) < RAMP.len()));
                assert!(
                    inked(&cells) > COLS * ROWS / 40,
                    "{figure:?} vanished at {n}"
                );
                let edge = (0..ROWS)
                    .any(|row| cells[row * COLS].step > 0 || cells[row * COLS + COLS - 1].step > 0)
                    || cells[..COLS]
                        .iter()
                        .chain(&cells[(ROWS - 1) * COLS..])
                        .any(|cell| cell.step > 0);
                assert!(!edge, "{figure:?} runs off the grid at {n}");
                let still = cells == last && last == before;
                assert!(!still, "{figure:?} stood still at {n}");
                before = std::mem::replace(&mut last, cells);
            }
        }
    }

    #[test]
    fn a_figure_becomes_another_from_what_was_seen_to_what_stands() {
        for (was, now) in ALL.into_iter().zip(ALL.into_iter().skip(1)) {
            let (mut was, mut now) = (Stance::of(was), Stance::of(now));
            moves_on(&mut was);
            moves_on(&mut now);
            let at = |share| now.cells_out_of(&was, share);
            assert!(at(0.) == was.cells(), "{now:?} did not begin as {was:?}");
            assert!(at(1.) == now.cells(), "{was:?} did not end as {now:?}");
            assert!(inked(&at(0.5)) > COLS * ROWS / 40, "nothing before {now:?}");
        }
    }

    #[test]
    fn the_tape_is_on_the_duck_that_founded_and_on_nothing_else() {
        for figure in ALL {
            let cells = Stance::of(figure).cells();
            let duck =
                figure.shows_its_front(0.).is_some() && format!("{figure:?}").starts_with("Duck");
            assert_eq!(cells.iter().any(|cell| cell.tape), duck, "{figure:?}");
        }
    }

    #[test]
    fn each_one_that_follows_the_duck_is_seen() {
        let seen = [0, 1, 2, 3].map(|by| Stance::of(Figure::followed(by)).cells());
        for (fewer, more) in seen[1..].iter().zip(&seen[2..]) {
            assert!(inked(more) > inked(fewer) + 40);
        }
        assert_eq!(Figure::followed(9), Figure::followed(3));
    }

    #[test]
    fn a_figure_turned_by_hand_comes_back_to_show_its_front() {
        let same = |a: Rotation, b: Rotation| {
            let pairs = a.0.into_iter().flatten().zip(b.0.into_iter().flatten());
            pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-4)
        };
        let mut duck = Stance::of(Figure::Duck);
        let front = duck.turn;
        duck.turn = duck.turn.then(rotation(1.2, 2., 0.));
        let held = duck.turn;
        duck.turns_on(0.1, [0., 0.], 0.);
        assert!(same(duck.turn, held), "moved before its own motion is back");
        duck.turns_on(0.1, [0., 0.], 1.);
        assert!(same(duck.turn, front), "{:?}", duck.turn);
    }

    #[test]
    fn the_ring_is_solid_where_it_is_seen() {
        let cells = Stance::of(Figure::Ring).cells();
        for row in cells.chunks(COLS) {
            let inked: Vec<usize> = (0..COLS).filter(|&col| row[col].step > 0).collect();
            if let (Some(&first), Some(&last)) = (inked.first(), inked.last()) {
                let runs = (first..=last)
                    .filter(|&col| row[col].step > 0 && (col == first || row[col - 1].step == 0))
                    .count();
                assert!(runs <= 2, "a hole in {row:?}");
            }
        }
    }

    #[test]
    fn many_small_turns_stay_a_rotation() {
        let mut turn = Stance::of(Figure::Roll).turn;
        for _ in 0..100_000 {
            turn = turn.then(rotation(0.021, 0.031, 0.009));
        }
        let rows = turn.0;
        for i in 0..3 {
            for j in 0..3 {
                let want = if i == j { 1. } else { 0. };
                assert!((dot3(rows[i], rows[j]) - want).abs() < 1e-4, "{rows:?}");
            }
        }
    }
}
