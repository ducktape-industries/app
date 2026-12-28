//! From one figure to the next: its blocks fall onto a heap, and the next one is built up out of them. All of it follows one clock in
//! seconds, so a hand can hold it, run it on or run it back. Here is which block becomes which; where each is at a moment is
//! `paper.wgsl`'s.

use bytemuck::NoUninit;

use crate::kinds::Block;
use crate::space::chance;
use crate::things::Grid;

/// How long the blocks take, and how long the first figure takes to be stacked up.
pub const TURNS: f32 = 1.24;
pub const STACKS: f32 = 1.35;
/// How many times faster a turn goes at most, when someone wants to be further on: a place of the page changes a few times with every
/// turn, and must not flash more than three times in a second.
pub const HURRIES: f32 = 1.4;
/// How far into a turn a finger takes it, how fast it goes after the finger at most, and how fast it goes back, in its own seconds: what
/// fell stands up again on the way back, so a page that is rubbed to and fro flashes unless one of the ways is slow.
pub const HELD_UNTIL: f32 = 0.34;
pub const HELD_GOES: f32 = 0.6;
pub const GOES_BACK: f32 = 0.2;
/// How many pictures of it a second shows at most, however fast the screen is: with each more places are seen passed by a block.
pub const PICTURES_A_SECOND: f32 = 90.;

/// How often blocks pass a place of the page on their way, taken over all places.
const PASSES: f32 = 12.;

/// A block that is one thing's now and the other's then: across, down, how large and which kind, then where on the heap it lands, and
/// two chances of its own, by which it is late and is seen, falling and rising.
#[repr(C)]
#[derive(Clone, Copy, Debug, NoUninit)]
pub struct Flies {
    was: [f32; 4],
    goes: [f32; 4],
    heap: [f32; 4],
}

fn told(block: &Block) -> [f32; 4] {
    let [x, y] = block.at.map(f32::from);
    [x, y, f32::from(block.size), f32::from(block.kind)]
}

/// The share of the blocks that is not seen on its way. A block is as large on a large page as on a small one and goes further there, so
/// more of them pass every place, and each flashes there as it does: only so many are seen that they pass one `PASSES` times.
pub fn unseen(flies: &[Flies], grid: &Grid) -> f32 {
    let ways = flies.iter().flat_map(|one| {
        let [across, down, ..] = one.heap;
        let way = move |[x, y, size, _]: [f32; 4]| size * (across - x).hypot(down - y);
        [one.was, one.goes].map(way)
    });
    let passes = ways.sum::<f32>() / (grid.cols * grid.rows) as f32;
    1. - (PASSES / passes.max(PASSES))
}

fn own_chance(block: &Block) -> f32 {
    chance(i32::from(block.at[0]), i32::from(block.at[1]))
}

/// A kind goes to its own kind, and a size to its own size.
fn sorted(blocks: &[Block]) -> Vec<Block> {
    let mut all = blocks.to_vec();
    let key = |block: &Block| (block.kind, block.size, (own_chance(block) * 65536.) as u32);
    all.sort_by_cached_key(key);
    all
}

pub fn turned(from: &[Block], to: &[Block], grid: &Grid, seed: i32) -> Vec<Flies> {
    let (from, to) = (sorted(from), sorted(to));
    let (wide, tall, fine) = (grid.cols as f32, grid.rows as f32, grid.fine);
    let many = if from.is_empty() || to.is_empty() {
        0
    } else {
        from.len().max(to.len())
    };
    (0..many)
        .map(|i| {
            let by = |j: i32| chance(i as i32, seed + j);
            let middle = by(0) + by(11);
            let high = (1. - (middle - 1.).abs()) * 0.30 * tall + 8. * fine;
            Flies {
                was: told(&from[i * from.len() / many]),
                goes: told(&to[i * to.len() / many]),
                heap: [
                    wide * (0.02 + 0.48 * middle),
                    tall - high * by(23) - 3. * fine,
                    by(31),
                    by(41),
                ],
            }
        })
        .collect()
}

/// A figure being stacked up for the first time, from its foot: its blocks were nothing, and fall in from over the page.
pub fn stacked(blocks: &[Block]) -> Vec<Flies> {
    (blocks.iter())
        .map(|block| {
            let goes = told(block);
            let [x, _, _, kind] = goes;
            let [across, down] = block.at.map(i32::from);
            Flies {
                was: [x, 0., 0., kind],
                goes,
                heap: [x, 0., own_chance(block), chance(down, across)],
            }
        })
        .collect()
}
