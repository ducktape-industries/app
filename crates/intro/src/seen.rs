//! How a thing is seen from beat to beat. Two things break it, and both keep to the grid: what has moved leaves itself behind, each
//! time as one flat print, fainter as it is older; and now and then a run of tiles hangs, stands some tiles aside as it was a
//! moment ago, and is right again. Nothing else ever trembles.

use wgpu::{CommandEncoder, Texture, TextureView};

use crate::gpu::{Gpu, copy, view};
use crate::kinds::{Fit, KIND};
use crate::space::chance;

const HANGS_EVERY: i64 = 7;
const HANGS_FOR: i64 = 4;
const HANGS_ONE_IN: f32 = 0.55;
const LONGEST_GAP: i64 = 30;
/// How many of its pasts a thing has: the newest is where it is still, or nearly.
const PASTS: usize = 3;

/// How a thing breaks, and what stands in front in it is parted from what is behind.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub fit: Fit,
    /// The prints of what it leaves behind, the newest first, and how many beats lie between one and the next.
    pub ghosts: [u8; PASTS - 1],
    pub every: i64,
    /// Only what is at least this light leaves itself behind.
    pub leaves: Option<f32>,
    /// How much farther off what is behind has to be for a line to be left round what is in front, and how many cells wide that
    /// line is.
    pub gap: f32,
    pub wide: i32,
    /// What that line is of.
    pub page: u8,
}

impl Look {
    /// Every kind it is ever printed in.
    pub fn kinds(&self) -> impl Iterator<Item = u8> {
        let steps = self.fit.steps.iter().map(|(_, kind)| *kind);
        steps.chain(self.ghosts).chain([self.page])
    }
}

/// A run of tiles that hangs: the rows it may start in, the first of them that has something in it being taken; its first column, how
/// long and how high it is, and by how many tiles it stands aside.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    pub rows: [i32; 6],
    pub x: i32,
    pub long: i32,
    pub high: i32,
    pub aside: i32,
}

/// What a beat does to a thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    /// Whether it comes soon enough after the last one for that to be remembered, and how many pasts there are then.
    pub follows: bool,
    pasts: usize,
    /// Whether the thing leaves itself behind, and whether what will hang is taken now.
    pub leaves: bool,
    pub holds: bool,
    /// Which hanging this is, and how many beats it has lasted.
    pub hung: Option<(i32, i64)>,
}

impl Beat {
    pub fn ghosts(&self, of: [u8; PASTS - 1]) -> [u32; PASTS - 1] {
        let shows = |i: usize| self.pasts > i + 1;
        std::array::from_fn(|i| if shows(i) { u32::from(of[i]) } else { 0 })
    }

    pub fn hangs(&self, [wide, tall]: [f32; 2]) -> [Run; 3] {
        let Some((turn, lasts)) = self.hung else {
            return [Run::default(); 3];
        };
        std::array::from_fn(|k| {
            let by = |j: i32| chance(turn, k as i32 + j);
            let side = if by(15) < 0.5 { -1. } else { 1. };
            let slack = if lasts < 2 { 1. } else { 0.5 };
            Run {
                rows: std::array::from_fn(|may| {
                    let own = chance(turn, k as i32 * 11 + may as i32 + 20);
                    (own * tall) as i32
                }),
                x: (by(7) * wide * 0.6) as i32,
                long: 5 + (by(9) * wide * 0.6) as i32,
                high: 1 + (by(5).powf(1.5) * 4.) as i32,
                aside: ((1. + by(13) * 3.) * side * slack).round() as i32,
            }
        })
    }
}

/// What a thing's last beats leave for its next.
pub struct Seen {
    last: Option<i64>,
    pasts: usize,
    /// Which of its pasts is the newest, and which of the two before and now is now.
    newest: usize,
    now: usize,
    told: [Texture; 2],
    past: [Texture; PASTS],
    pub held: Texture,
    /// Its kinds as it is shown.
    pub laid: Texture,
}

impl Seen {
    pub fn new(gpu: &Gpu, size: [u32; 2]) -> Self {
        let made = |name| gpu.texture(name, size, KIND);
        Self {
            last: None,
            pasts: 0,
            newest: 0,
            now: 0,
            told: ["before", "now"].map(made),
            past: ["past"; PASTS].map(made),
            held: made("held"),
            laid: made("laid"),
        }
    }

    pub fn goes(&mut self, beat: i64, every: i64) -> Beat {
        let soon = |last: i64| (last..=last + LONGEST_GAP).contains(&beat);
        let follows = self.last.is_some_and(soon);
        if !follows {
            (self.last, self.pasts) = (None, 0);
        }
        let leaves = self.last != Some(beat) && beat % every == 0;
        let (turn, lasts) = (beat.div_euclid(HANGS_EVERY), beat.rem_euclid(HANGS_EVERY));
        let turn = turn as i32;
        let hangs = follows && lasts < HANGS_FOR && chance(turn, 3) <= HANGS_ONE_IN;
        self.last = Some(beat);
        Beat {
            follows,
            pasts: self.pasts,
            leaves,
            holds: !follows || lasts == 0,
            hung: hangs.then_some((turn, lasts)),
        }
    }

    /// Room for what a beat tells of each cell, after what the last one told.
    pub fn told(&mut self) -> [TextureView; 2] {
        let before = self.now;
        self.now = 1 - before;
        [before, self.now].map(|which| view(&self.told[which]))
    }

    /// Its pasts, but the newest.
    pub fn pasts(&self) -> [TextureView; PASTS - 1] {
        std::array::from_fn(|i| view(&self.past[(self.newest + 1 + i) % PASTS]))
    }

    /// What was told last becomes its newest past.
    pub fn leaves(&mut self, encoder: &mut CommandEncoder) {
        self.newest = (self.newest + PASTS - 1) % PASTS;
        self.pasts = (self.pasts + 1).min(PASTS);
        copy(encoder, &self.told[self.now], &self.past[self.newest]);
    }
}
