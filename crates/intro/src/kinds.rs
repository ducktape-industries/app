//! A light turned into a few kinds of print, clean at its edges: each cell gets one kind, specks go with their neighbours, and what
//! is deep keeps a bare rim. The questions a cell asks about its neighbours are `kinds.wgsl`'s; here is in what order they are asked.

use bytemuck::{Pod, Zeroable};
use wgpu::{
    BindingResource, CommandEncoder, FilterMode, RenderPipeline, Sampler, SamplerDescriptor,
    Texture, TextureFormat, TextureView,
};

use crate::gpu::{EMPTY, Gpu, OVER, Pipe, copy, filling, view};
use crate::seen::{Beat, Look, Seen};
use crate::things::Grid;

/// Kinds run from 1, the faintest print, to 6; from 4 on the letters are cut out of ink. 0 is left empty, and this one is bare ink.
pub const BARE: u8 = 7;
/// A cell's kind, and what else is told of it.
pub const KIND: TextureFormat = TextureFormat::R8Uint;

/// How light becomes kinds.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub range: [f32; 2],
    /// From how much ink on which kind it is, four of them at most.
    pub steps: &'static [(f32, u8)],
    /// How much what is next to a thing sets it off.
    pub crisp: f32,
    /// Over how many points each way grain is evened out.
    pub soft: f32,
    /// A cell with fewer than this many of its own kind about it goes with the most of its neighbours.
    pub least: u8,
    pub dark: bool,
    /// Whether what nothing covers is print too.
    pub whole: bool,
}

/// How far about a cell what sets it off stands, half of the narrowest thing that leaves itself behind, under how many points across
/// a deep thing is bare ink all through because letters would cut it, a tile's side, and how far apart it is looked for something to
/// hang, all in points.
const REACH: f32 = 10.;
const BROAD: f32 = 3.;
const THICK: f32 = 6.;
const TILE: f32 = 12.;
const SAMPLES: f32 = 4.;
/// What stood on a step stays there until it has left it by this much. A shade trembles by nearly as much from one picture to the next
/// while what it lies on turns, and a print that jumped to and fro with it would flash.
const HOLD: f32 = 0.04;
/// Less than there can be, and more.
const NEVER: f32 = 1e9;

/// All of it as `kinds.wgsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Rules {
    size: [i32; 2],
    soft: i32,
    reach: i32,
    steps: [[f32; 4]; 4],
    range: [f32; 2],
    crisp: f32,
    hold: f32,
    dark: u32,
    whole: f32,
    leaves: f32,
    least: u32,
    ghosts: [u32; 2],
    broad: i32,
    thick: i32,
    gap: f32,
    wide: i32,
    page: u32,
    tile: i32,
    rows: [[i32; 4]; 6],
    runs: [[i32; 4]; 3],
    samples: i32,
    rest: [i32; 3],
}

impl Rules {
    fn new(grid: &Grid, look: &Look, beat: &Beat) -> Self {
        let cells = |points: f32| (points * grid.fine).round() as i32;
        let (fit, tile) = (&look.fit, cells(TILE));
        let mut steps = [[NEVER; 4]; 4];
        for (to, (from, kind)) in steps.iter_mut().zip(fit.steps) {
            *to = [*from, f32::from(*kind), 0., 0.];
        }
        let size = [grid.cols, grid.rows].map(|side| side as i32);
        let tiles = [grid.cols, grid.rows].map(|side| side.div_ceil(tile as usize) as f32);
        let runs = beat.hangs(tiles);
        Self {
            size,
            soft: cells(fit.soft),
            reach: cells(REACH),
            steps,
            range: fit.range,
            crisp: fit.crisp,
            hold: if beat.follows { HOLD } else { -1. },
            dark: u32::from(fit.dark),
            whole: f32::from(u8::from(fit.whole)),
            leaves: look.leaves.unwrap_or(-1.),
            least: u32::from(fit.least),
            ghosts: beat.ghosts(look.ghosts),
            broad: cells(BROAD),
            thick: cells(THICK),
            gap: look.gap,
            wide: look.wide,
            page: u32::from(look.page),
            tile,
            rows: std::array::from_fn(|may| {
                let [a, b, c] = [0, 1, 2].map(|k: usize| runs[k].rows[may]);
                [a, b, c, 0]
            }),
            runs: runs.map(|run| [run.x, run.long, run.high, run.aside * tile]),
            samples: cells(SAMPLES),
            rest: [0; 3],
        }
    }
}

/// Which passes there are: each asks one question of every cell.
struct Asks {
    mean_across: Pipe,
    mean_down: Pipe,
    told: Pipe,
    worn_across: Pipe,
    worn_down: Pipe,
    grown_across: Pipe,
    marked: Pipe,
    evened: Pipe,
    parted: Pipe,
    hung: Pipe,
    rimmed_across: Pipe,
    rimmed_down: Pipe,
}

/// Turns light into kinds on one grid, and keeps the room it needs for that.
pub struct Press {
    gpu: Gpu,
    asks: Asks,
    evenly: Sampler,
    means: [TextureView; 3],
    wears: [TextureView; 2],
    kinds: [Texture; 2],
}

/// Which mean is asked for: that over the grain, or that about a cell.
const OWN: u32 = 0;
const ABOUT: u32 = 1;

impl Press {
    pub fn new(gpu: &Gpu, size: [u32; 2]) -> Self {
        const MEAN: TextureFormat = TextureFormat::Rg16Float;
        const WEAR: TextureFormat = TextureFormat::Rg8Unorm;
        let module = gpu.module("kinds", include_str!("kinds.wgsl"));
        let ask =
            |vertex, fragment, format| gpu.filler(&module, [vertex, fragment], &[], format, false);
        let every = |fragment, format| ask("everywhere", fragment, format);
        let evenly = SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..SamplerDescriptor::default()
        };
        Self {
            asks: Asks {
                mean_across: every("mean_across", MEAN),
                mean_down: every("mean_down", MEAN),
                told: every("told", KIND),
                worn_across: every("worn_across", WEAR),
                worn_down: every("worn_down", WEAR),
                grown_across: every("grown_across", WEAR),
                marked: every("marked", KIND),
                evened: every("evened", KIND),
                parted: every("parted", KIND),
                hung: ask("hanging", "hung", KIND),
                rimmed_across: every("rimmed_across", KIND),
                rimmed_down: every("rimmed_down", KIND),
            },
            evenly: gpu.device.create_sampler(&evenly),
            means: ["across", "own", "about"].map(|name| view(&gpu.texture(name, size, MEAN))),
            wears: ["worn", "grown"].map(|name| view(&gpu.texture(name, size, WEAR))),
            kinds: ["one", "other"].map(|name| gpu.texture(name, size, KIND)),
            gpu: gpu.clone(),
        }
    }

    /// Lays a light down as kinds the way a thing looks at a beat, in what is kept of it.
    pub fn lay(
        &self,
        encoder: &mut CommandEncoder,
        light: &TextureView,
        (grid, look): (&Grid, &Look),
        seen: &mut Seen,
        beat: i64,
    ) {
        use BindingResource::{Sampler, TextureView as Read};
        let (gpu, asks) = (&self.gpu, &self.asks);
        let beat = seen.goes(beat, look.every);
        let rules = gpu.uniform("rules", &Rules::new(grid, look, &beat));
        let mut fill = |ask: &RenderPipeline,
                        which: u32,
                        into: &TextureView,
                        reads: &[(u32, BindingResource)]| {
            let mut pass = filling(encoder, into, None, EMPTY);
            let rules = (0, rules.as_entire_binding());
            let reads: Vec<_> = [rules].into_iter().chain(reads.iter().cloned()).collect();
            gpu.give(&mut pass, ask, &reads);
            pass.draw(0..3, which..which + 1);
        };

        let [across, own, about] = &self.means;
        let evenly = (2, Sampler(&self.evenly));
        for (which, mean) in [(OWN, own), (ABOUT, about)] {
            let from = [(1, Read(light)), evenly.clone()];
            fill(&asks.mean_across, which, across, &from);
            let from = [(1, Read(across)), evenly.clone()];
            fill(&asks.mean_down, which, mean, &from);
        }
        let [before, now] = seen.told();
        let told = [
            (1, Read(light)),
            (3, Read(own)),
            (4, Read(about)),
            (6, Read(&before)),
        ];
        fill(&asks.told, 0, &now, &told);

        let [worn, grown] = &self.wears;
        let [once, twice] = seen.pasts();
        let left = [(5, Read(&now)), (6, Read(&once)), (7, Read(&twice))];
        fill(&asks.worn_across, 0, worn, &left);
        fill(&asks.worn_down, 0, grown, &[(8, Read(worn))]);
        fill(&asks.grown_across, 0, worn, &[(8, Read(grown))]);
        let [one, other] = [&self.kinds[0], &self.kinds[1]].map(view);
        let [now, once, twice] = left;
        let left = [now, once, twice, (8, Read(worn))];
        fill(&asks.marked, 0, &one, &left);
        fill(&asks.evened, 0, &other, &[(5, Read(&one))]);
        fill(&asks.evened, 0, &one, &[(5, Read(&other))]);
        fill(
            &asks.parted,
            0,
            &other,
            &[(1, Read(light)), (5, Read(&one))],
        );

        if beat.holds {
            copy(encoder, &self.kinds[1], &seen.held);
        }
        let held = view(&seen.held);
        if beat.hung.is_some() {
            let mut pass = filling(encoder, &other, None, OVER);
            let reads = [(0, rules.as_entire_binding()), (6, Read(&held))];
            gpu.give(&mut pass, &asks.hung, &reads);
            pass.draw(0..4, 0..3);
        }
        if beat.leaves {
            seen.leaves(encoder);
        }
        let mut fill = |ask: &RenderPipeline, into: &TextureView, from: &TextureView| {
            let mut pass = filling(encoder, into, None, EMPTY);
            let reads = [(0, rules.as_entire_binding()), (5, Read(from))];
            gpu.give(&mut pass, ask, &reads);
            pass.draw(0..3, 0..1);
        };
        fill(&asks.rimmed_across, &one, &other);
        fill(&asks.rimmed_down, &view(&seen.laid), &one);
    }
}

/// A square of one kind: where, how many cells each way, which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub at: [u16; 2],
    pub size: u16,
    pub kind: u8,
}

/// How large a block may be, in points.
const BIGGEST: f32 = 16.;
const MIXED: u8 = 9;

/// As few blocks as will do: a square is cut in four only where it is not of one kind.
pub fn cut(kind: &[u8], cols: usize, fine: f32) -> Vec<Block> {
    let biggest = ((BIGGEST * fine) as usize).next_power_of_two();
    let rows = kind.len() / cols;
    let wide = cols.div_ceil(biggest) * biggest;
    let tall = rows.div_ceil(biggest) * biggest;
    let mut first = vec![0; wide * tall];
    for (r, to) in first.chunks_exact_mut(wide).enumerate() {
        let from = &kind[r.min(rows - 1) * cols..][..cols];
        to[..cols].copy_from_slice(from);
        to[cols..].fill(from[cols - 1]);
    }
    let mut levels = vec![(wide, first)];
    while 1 << (levels.len() - 1) < biggest {
        let (wide, below) = &levels[levels.len() - 1];
        let half = wide / 2;
        let joined = (0..below.len() / 4)
            .map(|i| {
                let at = i / half * 2 * wide + i % half * 2;
                let own = below[at];
                let alike = [at + 1, at + wide, at + wide + 1];
                let one = alike.into_iter().all(|near| below[near] == own);
                if one { own } else { MIXED }
            })
            .collect();
        levels.push((half, joined));
    }
    struct Cutting<'a> {
        levels: &'a [(usize, Vec<u8>)],
        size: [usize; 2],
        out: Vec<Block>,
    }
    impl Cutting<'_> {
        fn go(&mut self, level: usize, x: usize, y: usize) {
            let (at, side) = ([x << level, y << level], 1 << level);
            if at[0] >= self.size[0] || at[1] >= self.size[1] {
                return;
            }
            let (wide, kinds) = &self.levels[level];
            match kinds[y * wide + x] {
                0 => {}
                MIXED => {
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        self.go(level - 1, x * 2 + dx, y * 2 + dy);
                    }
                }
                kind => self.out.push(Block {
                    at: at.map(|at| at as u16),
                    size: side,
                    kind,
                }),
            }
        }
    }
    let top = levels.len() - 1;
    let mut cutting = Cutting {
        levels: &levels,
        size: [cols, rows],
        out: Vec::new(),
    };
    for y in 0..tall / biggest {
        for x in 0..wide / biggest {
            cutting.go(top, x, y);
        }
    }
    cutting.out
}
