// Kinds and blocks as a picture: every point of the screen is some of the ink over the page.

struct Paper {
    page: vec4<f32>,
    ink: vec4<f32>,
    // the grid in cells, how many points of the screen a cell has each way, and how many cells a point of the page has
    size: vec2<f32>,
    dots: i32,
    fine: f32,
    // for a figure that stands: how many cells a tile has, and the turn its words are at, below nought if they are at rest
    tile: i32,
    turn: i32,
    // for blocks on their way: how long they have been, and the share of them that is not seen
    at: f32,
    unseen: f32,
}

@group(0) @binding(0) var<uniform> paper: Paper;
@group(0) @binding(1) var kinds: texture_2d<u32>;
@group(0) @binding(2) var sheets: texture_2d_array<f32>;
@group(0) @binding(3) var sheets_after: texture_2d_array<f32>;

const BARE: u32 = 7u;
const SIDE: i32 = 1024;
const OTHERS_ONE_IN: f32 = 0.06;

// The same number from 0 to 1 as `space::chance` has for the same two.
fn chance(i: i32, j: i32) -> f32 {
    var x = ((u32(i) + 1u) * 374761393u) ^ ((u32(j) + 7u) * 668265263u);
    x = (x ^ (x >> 13u)) * 1274126177u;
    return f32(x ^ (x >> 16u)) / 4294967296.0;
}

// Now and then the words of one whole tile are others.
fn others(tile: vec2<i32>) -> vec2<i32> {
    let own = tile.y * 4096 + tile.x;
    if paper.turn < 0 || chance(own, paper.turn) >= OTHERS_ONE_IN {
        return vec2(0);
    }
    let more = vec2(chance(own, paper.turn + 7919), chance(own, paper.turn + 15838));
    return vec2<i32>(more * f32(SIDE));
}

fn inked(much: f32) -> vec4<f32> {
    return mix(paper.page, paper.ink, much);
}

@vertex
fn everywhere(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn standing(@builtin(position) on: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(on.xy);
    let cell = at / paper.dots;
    let kind = textureLoad(kinds, cell, 0).r;
    let printed = (at + others(cell / paper.tile)) % SIDE;
    let print = textureLoad(sheets, printed, i32(kind) - 1, 0).r;
    let much = select(select(print, 1.0, kind == BARE), 0.0, kind == 0u);
    return inked(much);
}

struct Block {
    // where it was and where it goes: across, down, how large and which kind
    @location(0) was: vec4<f32>,
    @location(1) goes: vec4<f32>,
    // where on the heap it lands, and two chances of its own, by which it is late and is seen, falling and rising
    @location(2) heap: vec4<f32>,
}

struct Flying {
    @builtin(position) on: vec4<f32>,
    @location(0) printed: vec2<f32>,
    @location(1) @interpolate(flat) kind: u32,
    @location(2) @interpolate(flat) arrives: u32,
}

fn part(x: f32, starts: f32, ends: f32) -> f32 {
    return clamp((x - starts) / (ends - starts), 0.0, 1.0);
}

fn on_screen(at: vec2<f32>) -> vec2<f32> {
    return floor(at * f32(paper.dots) + 0.5);
}

fn flies(i: u32, at: vec3<f32>, size: vec2<f32>, home: vec2<f32>, kind: f32, arrives: bool) -> Flying {
    let starts = on_screen(at.xy);
    let side = vec2(f32(i & 1u), f32(i >> 1u)) * (on_screen(at.xy + size) - starts);
    let share = (starts + side) / (paper.size * f32(paper.dots));
    let place = vec4(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0, at.z, 1.0);
    return Flying(place, on_screen(home) + side, u32(kind), select(0u, 1u, arrives));
}

// What moves passes behind what lies still, and of what lies on the heap the last to leave is the nearest: a place of the page then
// changes a few times as a figure goes, and not with every block that passes. All of them would be a flash an eye can't bear, and
// `tests.rs` holds a turn to that.
const TRAILS: f32 = 0.1;
const MOVES: f32 = 0.2;
const LIES: f32 = 0.4;
const STANDS: f32 = 0.9;

// Those that are seen in the air are smaller there.
const SMALLER: f32 = 0.5;

fn is_seen(own: f32) -> bool {
    return own >= paper.unseen;
}

fn shrinks(own: f32, t: f32) -> f32 {
    let much = select(1.0, SMALLER, is_seen(own));
    return much * smoothstep(0.0, 0.25, t) * (1.0 - smoothstep(0.8, 1.0, t));
}

// How far on its way a block is. One that is not seen goes from where it was to where it comes while it is nothing.
fn went(own: f32, t: f32) -> f32 {
    return select(step(0.5, t), t, is_seen(own));
}

fn moves(i: u32, at: vec2<f32>, shrinks: f32, near: f32, block: vec4<f32>, arrives: bool) -> Flying {
    let size = block.z * (1.0 - shrinks);
    let starts = at + (block.z - size) * 0.5;
    return flies(i, vec3(starts, near), vec2(size), block.xy, block.w, arrives);
}

// A figure stacked up for the first time, from its foot.
@vertex
fn stacking(@builtin(vertex_index) i: u32, block: Block) -> Flying {
    let own = block.goes;
    let starts = 0.12 + 0.72 * (1.0 - own.y / paper.size.y) + 0.10 * block.heap.z;
    let t = part(paper.at, starts, starts + 0.20);
    let at = vec2(own.x, mix(-own.z - 10.0 * paper.fine, own.y, t * t));
    let near = select(MOVES, STANDS, t >= 1.0);
    let shows = t >= 1.0 || (t > 0.0 && is_seen(block.heap.w));
    return flies(i, vec3(at, near), select(vec2(0.0), own.zz, shows), own.xy, own.w, false);
}

fn falls(block: Block) -> f32 {
    let starts = 0.02 + 0.16 * (1.0 - block.was.y / paper.size.y) + 0.10 * block.heap.z;
    return part(paper.at, starts, starts + 0.30);
}

const FIRST_RISES: f32 = 0.52;
const LAST_RISES: f32 = 1.04;

fn starts_to_rise(block: Block) -> f32 {
    return FIRST_RISES + 0.42 * (1.0 - block.goes.y / paper.size.y) + 0.10 * block.heap.w;
}

fn falling(block: Block, down: f32) -> vec2<f32> {
    return vec2(mix(block.was.x, block.heap.x, down), mix(block.was.y, block.heap.y, down * down));
}

// A block of one figure falls onto the heap, and the other figure's is built up out of it.
@vertex
fn turning(@builtin(vertex_index) i: u32, block: Block) -> Flying {
    let leaves = starts_to_rise(block);
    if paper.at <= leaves {
        let down = falls(block);
        let lies = LIES + (STANDS - LIES) * part(leaves, FIRST_RISES, LAST_RISES);
        let near = select(select(MOVES, lies, down >= 1.0), STANDS, down <= 0.0);
        return moves(i, falling(block, went(block.heap.w, down)), shrinks(block.heap.w, down), near, block.was, false);
    }
    let up = part(paper.at, leaves, leaves + 0.18);
    let goes = block.goes;
    let on = went(block.heap.z, up);
    let slows = 1.0 - part(on, 0.5, 1.0);
    let at = vec2(mix(block.heap.x, goes.x, part(on, 0.0, 0.5)), mix(block.heap.y, goes.y, 1.0 - slows * slows));
    return moves(i, at, shrinks(block.heap.z, up), select(MOVES, STANDS, up >= 1.0), goes, true);
}

// The line a large one draws behind it as it falls.
@vertex
fn trailing(@builtin(vertex_index) i: u32, block: Block) -> Flying {
    let down = falls(block);
    let size = block.was.z;
    let in_fall = down > 0.0 && down < 1.0 && paper.at <= starts_to_rise(block);
    let draws = in_fall && size >= 6.0 * paper.fine && is_seen(block.heap.w);
    let long = 26.0 * paper.fine * down;
    let at = falling(block, down) + vec2(size * 0.3, -long);
    let line = select(vec2(0.0), vec2(max(size * 0.06, paper.fine), long), draws);
    return flies(i, vec3(at, TRAILS), line, block.was.xy, f32(BARE), false);
}

@fragment
fn flown(block: Flying) -> @location(0) vec4<f32> {
    let at = vec2<i32>(block.printed) % SIDE;
    let layer = i32(block.kind) - 1;
    let was = textureLoad(sheets, at, layer, 0).r;
    let goes = textureLoad(sheets_after, at, layer, 0).r;
    let print = select(was, goes, block.arrives == 1u);
    return inked(select(print, 1.0, block.kind == BARE));
}
