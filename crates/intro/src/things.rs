//! What stands on the pages. A thing says what is there at a moment, and how a hand moves it; how light that is is `stage`'s, and how
//! the light breaks into kinds of print `kinds`' and `seen`'s.

mod ducks;
mod engine;
mod pay;
mod pond;
mod roll;
mod track;

pub use pay::Hand;

use crate::gpu::Gpu;
use crate::kinds::Fit;
use crate::seen::Look;
use crate::space::{Pose, V3, add};
use crate::stage::{Band, Line, Mesh, Placed, Scene, Sun, View, stand};
use ducks::{Ducks, INK, WHITE};

/// The room a page has for its figure, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub size: [f32; 2],
    /// Screen points in a point.
    pub scale: f32,
    /// A wide page has its figure beside its words, a narrow one above them.
    pub wide: bool,
    /// Where the last page wants its tape: the middle of the strip and how wide it is.
    pub tape: [f32; 2],
}

/// The grid a thing is drawn on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub room: Room,
    /// How many screen points a cell has each way.
    pub dots: usize,
    /// How many cells a point has.
    pub fine: f32,
}

impl Room {
    /// A cell is as many whole screen points as make half a point, or the next after that: lines are drawn of cells, and would be
    /// uneven if a cell were no whole number of them.
    pub(crate) fn grid(self) -> Grid {
        let dots = (self.scale / 2.).ceil().max(1.);
        let fine = self.scale / dots;
        let [cols, rows] = self.size.map(|side| (side * fine).max(1.) as usize);
        Grid {
            cols,
            rows,
            room: self,
            dots: dots as usize,
            fine,
        }
    }
}

/// What a hand did to a thing, and what it has of its own from one moment to the next.
#[derive(Clone, Debug, Default)]
pub struct Play {
    pub yaw: f32,
    pub pitch: f32,
    /// How far a touch has run it on.
    pub push: f32,
    pub hand: Option<Hand>,
    paid: pay::Paid,
    startled: pond::Startled,
}

/// What is there at a moment, for a thing that is looked at from about itself.
struct Now<'a> {
    parts: Vec<Pose>,
    placed: Vec<Placed<'a>>,
    lines: Vec<Line>,
    bands: Vec<Band>,
}

pub(crate) trait Thing: Send {
    fn look(&self) -> &Look;
    fn scene(&mut self, play: &mut Play, time: f32) -> Scene<'_>;

    /// A hand went this many points across it.
    fn moved(&self, play: &mut Play, by: [f32; 2]);

    /// It was touched here, in points.
    fn touched(&self, _play: &mut Play, _at: [f32; 2], _time: f32) {}
}

/// The eye goes round a thing: a little by itself, and as far as a hand takes it.
fn about(yaw: f32, pitch: f32) -> V3 {
    [
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    ]
}

/// Something that is looked at from about itself and is never still.
trait Model: Send {
    fn shape(&self) -> &Mesh;
    fn now(&self, play: &Play, time: f32) -> Now<'_>;
}

/// Where such a thing is looked at from.
#[derive(Clone, Copy, Debug)]
struct Eye {
    at: V3,
    fov: f32,
    yaw: f32,
    pitch: f32,
    /// How much of the grid it fills.
    room: f32,
    sway: f32,
    reach: f32,
}

struct Turning<M> {
    model: M,
    look: Look,
    eye: Eye,
    far: f32,
    shift: [f32; 2],
    sun: Sun,
}

impl<M: Model> Turning<M> {
    fn new(
        model: M,
        look: Look,
        grid: Grid,
        eye: Eye,
        ends: &[V3],
        (way, fill): (V3, f32),
    ) -> Self {
        let from = about(eye.yaw, eye.pitch);
        let size = [grid.cols as f32, grid.rows as f32];
        let (far, shift) = stand(ends, eye.at, from, eye.fov, size, eye.room);
        let sun = Sun {
            way,
            fill,
            edge: edge(look.fit.dark),
            reach: eye.reach,
            middle: eye.at,
        };
        Self {
            model,
            look,
            eye,
            far,
            shift,
            sun,
        }
    }
}

const fn edge(dark: bool) -> f32 {
    if dark { 0.35 } else { -0.75 }
}

impl<M: Model> Thing for Turning<M> {
    fn look(&self) -> &Look {
        &self.look
    }

    fn scene(&mut self, play: &mut Play, time: f32) -> Scene<'_> {
        let Now {
            parts,
            placed,
            lines,
            bands,
        } = self.model.now(play, time);
        let own = Placed {
            shape: self.model.shape(),
            parts,
        };
        let eye = &self.eye;
        let yaw = eye.yaw + play.yaw + eye.sway * (time * 0.42).sin();
        let pitch = eye.pitch + play.pitch + 0.05 * (time * 0.31 + 1.).sin();
        Scene {
            placed: [own].into_iter().chain(placed).collect(),
            lines,
            bands,
            water: None,
            view: View {
                from: add(eye.at, about(yaw, pitch), self.far),
                at: eye.at,
                fov: eye.fov,
                shift: self.shift,
            },
            sun: self.sun,
        }
    }

    fn moved(&self, play: &mut Play, [x, y]: [f32; 2]) {
        play.yaw -= x * 0.009;
        play.pitch = (play.pitch + y * 0.006).clamp(-0.5, 0.9);
    }
}

/// How much light is which print. On paper a white thing stays white and its edges draw it.
const fn fit(dark: bool, crisp: f32, soft: f32, least: u8) -> Fit {
    let (range, steps): (_, &[(f32, u8)]) = if dark {
        ([0.02, 0.94], &[(0.08, 1), (0.29, 3), (0.60, 6)])
    } else {
        ([0.03, 0.92], &[(0.22, 1), (0.46, 3), (0.66, 5), (0.80, 6)])
    };
    Fit {
        range,
        steps,
        crisp,
        soft,
        least,
        dark,
        whole: false,
    }
}

const fn breaks(fit: Fit, gap: f32, wide: i32) -> Look {
    Look {
        fit,
        ghosts: [3, 1],
        every: 3,
        leaves: None,
        gap,
        wide,
        page: 0,
    }
}

/// A roll goes farther than anything else here, and what it left would stand beside it as a second roll: less of it stays, and for less
/// than half as long.
const fn rolls(dark: bool) -> Look {
    Look {
        ghosts: [3, 0],
        every: 2,
        ..breaks(fit(dark, 0.5, 1., 4), 0.3, 2)
    }
}

fn ducks(gpu: &Gpu, dark: bool) -> Ducks {
    Ducks::new(gpu, if dark { WHITE } else { INK })
}

/// The five figures, in the order of their pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Figure {
    Roll,
    Pond,
    Track,
    Engine,
    Pay,
}

impl Figure {
    pub const ALL: [Self; 5] = [Self::Roll, Self::Pond, Self::Track, Self::Engine, Self::Pay];
}

pub(crate) fn thing(gpu: &Gpu, figure: Figure, grid: Grid, dark: bool) -> Box<dyn Thing> {
    match figure {
        Figure::Roll => Box::new(roll::roll(gpu, grid, dark)),
        Figure::Pond => Box::new(pond::Pond::new(gpu, grid, dark)),
        Figure::Track => Box::new(track::track(gpu, grid, dark)),
        Figure::Engine => Box::new(engine::engine(gpu, grid, dark)),
        Figure::Pay => Box::new(pay::Pay::new(gpu, grid, dark)),
    }
}
