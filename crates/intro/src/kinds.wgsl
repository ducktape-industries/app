// A light turned into a few kinds of print, one small question to its neighbours at a time. A cell's kind runs from 0, left empty,
// to 7, bare ink; what else is told of a cell rides above its kind.

struct Rules {
    // the grid's size in cells
    size: vec2<i32>,
    // how far about a cell grain is evened out, and how far about it stands what sets it off
    soft: i32,
    reach: i32,
    // from how much ink on which kind it is
    steps: array<vec4<f32>, 4>,
    low: f32,
    high: f32,
    crisp: f32,
    // what stood on a step stays there until it has left it by this much; below nought nothing stood
    hold: f32,
    dark: u32,
    // 1 if what nothing covers is print too
    whole: f32,
    // from how light on a cell leaves itself behind; below nought all that is covered does
    leaves: f32,
    least: u32,
    // the prints of what was left behind, 0 for none
    ghosts: vec2<u32>,
    broad: i32,
    thick: i32,
    // how much farther off what is behind is, how wide the line round what is in front is, and what it is made of
    gap: f32,
    wide: i32,
    page: u32,
    tile: i32,
    // for each run of tiles that hangs: where it may start, its first column, how long and how high it is, and how far aside it stands
    rows: array<vec4<i32>, 6>,
    runs: array<vec4<i32>, 3>,
    samples: i32,
}

@group(0) @binding(0) var<uniform> rules: Rules;
@group(0) @binding(1) var light: texture_2d<f32>;
@group(0) @binding(2) var evenly: sampler;
@group(0) @binding(3) var own_mean: texture_2d<f32>;
@group(0) @binding(4) var about_mean: texture_2d<f32>;
@group(0) @binding(5) var kinds: texture_2d<u32>;
@group(0) @binding(6) var before: texture_2d<u32>;
@group(0) @binding(7) var older: texture_2d<u32>;
@group(0) @binding(8) var gone: texture_2d<f32>;

const NOWHERE: f32 = 1e9;
const KIND: u32 = 15u;
const TOLD: u32 = 16u;
const LETTERS_CUT_OUT: u32 = 4u;
const BARE: u32 = 7u;

struct Cell {
    @builtin(position) on: vec4<f32>,
    // which of the ways a question may be asked
    @location(0) @interpolate(flat) which: u32,
}

// One triangle over all of it.
@vertex
fn everywhere(@builtin(vertex_index) i: u32, @builtin(instance_index) which: u32) -> Cell {
    let corner = vec2(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0);
    return Cell(vec4(corner, 0.0, 1.0), which);
}

fn within(i: vec2<i32>) -> bool {
    return all(i >= vec2(0)) && all(i < rules.size);
}

// The mean of what stands within some cells of each, one way at a time: two of them a look, since a look between two is both.
fn mean(which: u32, at: vec2<f32>, way: vec2<f32>) -> vec2<f32> {
    let reach = select(rules.reach, rules.soft, which == 0u);
    let size = vec2<f32>(rules.size);
    var sum = textureSampleLevel(light, evenly, (at + way * f32(reach)) / size, 0.0);
    for (var i = 0; i < reach; i++) {
        let aside = f32(i * 2 - reach) + 0.5;
        sum += textureSampleLevel(light, evenly, (at + way * aside) / size, 0.0) * 2.0;
    }
    return sum.rg / f32(reach * 2 + 1);
}

@fragment
fn mean_across(cell: Cell) -> @location(0) vec4<f32> {
    return vec4(mean(cell.which, cell.on.xy, vec2(1.0, 0.0)), 0.0, 1.0);
}

@fragment
fn mean_down(cell: Cell) -> @location(0) vec4<f32> {
    return vec4(mean(cell.which, cell.on.xy, vec2(0.0, 1.0)), 0.0, 1.0);
}

fn step_of(ink: f32) -> u32 {
    var kind = 0u;
    for (var i = 0; i < 4; i++) {
        if ink > rules.steps[i].x {
            kind = u32(rules.steps[i].y);
        }
    }
    return kind;
}

fn over_its_cover(mean: vec2<f32>) -> f32 {
    return mean.r / max(max(mean.g, rules.whole), 1e-4);
}

// Which kind a cell is, and whether it is something that leaves itself behind.
@fragment
fn told(cell: Cell) -> @location(0) u32 {
    let i = vec2<i32>(cell.on.xy);
    let seen = textureLoad(light, i, 0);
    let covered = max(seen.g, rules.whole) > 0.5;
    let leaves = select(seen.r > rules.leaves, covered, rules.leaves < 0.0);
    let more = select(0u, TOLD, leaves);
    if !covered {
        return more;
    }
    let own = over_its_cover(textureLoad(own_mean, i, 0).rg);
    let about = over_its_cover(textureLoad(about_mean, i, 0).rg);
    let set_off = clamp(own + rules.crisp * (own - about), 0.0, 1.0);
    let spread = clamp((set_off - rules.low) / (rules.high - rules.low), 0.0, 1.0);
    let ink = select(1.0 - spread, spread, rules.dark == 1u);
    let was = textureLoad(before, i, 0).r & KIND;
    let nearly = step_of(ink - rules.hold) == was || step_of(ink + rules.hold) == was;
    return more | select(step_of(ink), was, nearly && rules.hold >= 0.0);
}

fn told_of(told: u32) -> f32 {
    return select(0.0, 1.0, told >= TOLD);
}

// Where it was, once and twice as long ago, and is not.
fn left(i: vec2<i32>) -> vec2<f32> {
    if !within(i) {
        return vec2(0.0);
    }
    let was = vec2(told_of(textureLoad(before, i, 0).r), told_of(textureLoad(older, i, 0).r));
    return was * (1.0 - told_of(textureLoad(kinds, i, 0).r));
}

// Of what it left only what is broad is kept, a mere sliver at an edge is not: it is worn off from all sides, and grown again.
@fragment
fn worn_across(cell: Cell) -> @location(0) vec4<f32> {
    let i = vec2<i32>(cell.on.xy);
    var least = vec2(1.0);
    for (var by = -rules.broad; by <= rules.broad; by++) {
        least = min(least, left(i + vec2(by, 0)));
    }
    return vec4(least, 0.0, 1.0);
}

fn gone_at(i: vec2<i32>) -> vec2<f32> {
    return select(vec2(0.0), textureLoad(gone, clamp(i, vec2(0), rules.size - 1), 0).rg, within(i));
}

@fragment
fn worn_down(cell: Cell) -> @location(0) vec4<f32> {
    let i = vec2<i32>(cell.on.xy);
    var least = vec2(1.0);
    for (var by = -rules.broad; by <= rules.broad; by++) {
        least = min(least, gone_at(i + vec2(0, by)));
    }
    return vec4(least, 0.0, 1.0);
}

@fragment
fn grown_across(cell: Cell) -> @location(0) vec4<f32> {
    let i = vec2<i32>(cell.on.xy);
    var most = vec2(0.0);
    for (var by = -rules.broad; by <= rules.broad; by++) {
        most = max(most, gone_at(i + vec2(by, 0)));
    }
    return vec4(most, 0.0, 1.0);
}

@fragment
fn marked(cell: Cell) -> @location(0) u32 {
    let i = vec2<i32>(cell.on.xy);
    var most = vec2(0.0);
    for (var by = -rules.broad; by <= rules.broad; by++) {
        most = max(most, gone_at(i + vec2(0, by)));
    }
    most *= left(i);
    var kind = textureLoad(kinds, i, 0).r & KIND;
    for (var ghost = 0; ghost < 2; ghost++) {
        let shows = most[ghost] > 0.5 && rules.ghosts[ghost] != 0u;
        if shows && (rules.leaves >= 0.0 || kind == 0u) {
            kind = rules.ghosts[ghost];
        }
    }
    return kind;
}

// Specks go with the most of their neighbours.
@fragment
fn evened(cell: Cell) -> @location(0) u32 {
    let i = vec2<i32>(cell.on.xy);
    let own = textureLoad(kinds, i, 0).r;
    if any(i < vec2(1)) || any(i >= rules.size - 1) {
        return own;
    }
    var many = array<u32, 8>();
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            many[textureLoad(kinds, i + vec2(x, y), 0).r & 7u] += 1u;
        }
    }
    if many[own & 7u] >= rules.least {
        return own;
    }
    var most = own;
    var times = 0u;
    for (var kind = 0u; kind < 8u; kind++) {
        if many[kind] > times {
            times = many[kind];
            most = kind;
        }
    }
    return most;
}

fn far(i: vec2<i32>) -> f32 {
    let seen = textureLoad(light, clamp(i, vec2(0), rules.size - 1), 0);
    return select(NOWHERE, seen.b / max(seen.g, 0.01), seen.g > 0.0);
}

// A line is left round what is in front.
@fragment
fn parted(cell: Cell) -> @location(0) u32 {
    let i = vec2<i32>(cell.on.xy);
    let kind = textureLoad(kinds, i, 0).r;
    let own = far(i);
    var nearest = own;
    for (var y = -rules.wide; y <= rules.wide; y++) {
        for (var x = -rules.wide; x <= rules.wide; x++) {
            nearest = min(nearest, far(i + vec2(x, y)));
        }
    }
    let behind = own - nearest > rules.gap && own < NOWHERE / 10.0;
    return select(kind, rules.page, behind && (kind != 0u || rules.page != 0u));
}

struct Hung {
    @builtin(position) on: vec4<f32>,
    @location(0) @interpolate(flat) aside: i32,
}

fn filled(y: i32) -> bool {
    let row = min(y * rules.tile + rules.tile / 2, rules.size.y - 1);
    var many = 0;
    for (var x = 0; x < rules.size.x; x += rules.samples) {
        many += select(0, 1, textureLoad(before, vec2(x, row), 0).r != 0u);
    }
    return many > 8;
}

// A run of tiles, where there is something to hang.
@vertex
fn hanging(@builtin(vertex_index) i: u32, @builtin(instance_index) which: u32) -> Hung {
    let run = rules.runs[which];
    var y = -1;
    for (var k = 5; k >= 0; k--) {
        let row = rules.rows[k][which];
        if filled(row) {
            y = row;
        }
    }
    let corner = vec2(i32(i & 1u), i32(i >> 1u));
    let on = min((vec2(run.x, y) + corner * run.yz) * rules.tile, rules.size);
    let share = vec2<f32>(on) / vec2<f32>(rules.size);
    let place = vec4(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0, 0.0, 1.0);
    return Hung(select(place, vec4(2.0, 2.0, 2.0, 1.0), y < 0), run.w);
}

// It shows what was there a moment ago, some tiles aside. From beyond the edge there is nothing to show, and what stands stays.
@fragment
fn hung(run: Hung) -> @location(0) u32 {
    let i = vec2<i32>(run.on.xy) - vec2(run.aside, 0);
    if !within(i) {
        discard;
    }
    return textureLoad(before, i, 0).r;
}

fn is_deep(i: vec2<i32>, way: vec2<i32>) -> bool {
    if !within(i) {
        return false;
    }
    let told = textureLoad(kinds, i, 0).r;
    return select(told >= TOLD, (told & KIND) > LETTERS_CUT_OUT, way.y == 0);
}

fn runs_on(i: vec2<i32>, way: vec2<i32>) -> i32 {
    var long = 0;
    while long < rules.thick && is_deep(i + way * (long + 1), abs(way)) {
        long++;
    }
    return long;
}

// Whether a cell is well inside something deep that is thick enough to carry letters.
fn inside(i: vec2<i32>, way: vec2<i32>) -> bool {
    if !is_deep(i, way) {
        return false;
    }
    let back = runs_on(i, -way);
    let on = runs_on(i, way);
    return back > 0 && on > 0 && back + on + 1 >= rules.thick;
}

@fragment
fn rimmed_across(cell: Cell) -> @location(0) u32 {
    let i = vec2<i32>(cell.on.xy);
    let kind = textureLoad(kinds, i, 0).r;
    return kind | select(0u, TOLD, inside(i, vec2(1, 0)));
}

@fragment
fn rimmed_down(cell: Cell) -> @location(0) u32 {
    let i = vec2<i32>(cell.on.xy);
    let kind = textureLoad(kinds, i, 0).r & KIND;
    return select(kind, BARE, kind > LETTERS_CUT_OUT && !inside(i, vec2(0, 1)));
}
