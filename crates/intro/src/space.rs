//! Places and shapes in three dimensions: where a part stands, and what it is made of. Shapes are built once out of tubes, rings,
//! boxes, sweeps and soft skins, and a scene then says where each part of them stands now.

use bytemuck::NoUninit;

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scaled(a: V3, k: f32) -> V3 {
    a.map(|x| x * k)
}

pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}

pub fn unit(a: V3) -> V3 {
    let long = length(a);
    scaled(a, if long > 0. { 1. / long } else { 1. })
}

pub fn between(a: V3, b: V3, t: f32) -> V3 {
    add(a, sub(b, a), t)
}

pub fn smooth(x: f32, from: f32, to: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// A number from 0 to 1 that is always the same for the same two.
pub fn chance(i: i32, j: i32) -> f32 {
    let mut x = (i.wrapping_add(1)).wrapping_mul(374_761_393) as u32
        ^ (j.wrapping_add(7)).wrapping_mul(668_265_263) as u32;
    x = (x ^ (x >> 13)).wrapping_mul(1_274_126_177);
    ((x ^ (x >> 16)) as f64 / 4_294_967_296.) as f32
}

/// Where a part stands: three rows of a matrix.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, NoUninit, PartialEq)]
pub struct Pose(pub [f32; 12]);

impl Pose {
    pub const STILL: Self = Self([1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.]);

    pub fn at(at: V3) -> Self {
        Self([1., 0., 0., at[0], 0., 1., 0., at[1], 0., 0., 1., at[2]])
    }

    pub fn turn(axis: V3, angle: f32) -> Self {
        Self::turn_about(axis, angle, [0.; 3])
    }

    pub fn turn_about(axis: V3, angle: f32, o: V3) -> Self {
        let ([x, y, z], (s, c)) = (unit(axis), angle.sin_cos());
        let k = 1. - c;
        let rows = [
            [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
            [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
            [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
        ];
        let mut out = [0.; 12];
        for (r, row) in rows.into_iter().enumerate() {
            out[r * 4..r * 4 + 3].copy_from_slice(&row);
            out[r * 4 + 3] = o[r] - dot(row, o);
        }
        Self(out)
    }

    pub fn sized(k: V3) -> Self {
        Self([k[0], 0., 0., 0., 0., k[1], 0., 0., 0., 0., k[2], 0.])
    }

    /// Pressed together from above, down to `y`.
    pub fn pressed(k: f32, y: f32) -> Self {
        Self([1., 0., 0., 0., 0., k, 0., y * (1. - k), 0., 0., 1., 0.])
    }

    pub fn frame(x: V3, y: V3, z: V3, o: V3) -> Self {
        Self([
            x[0], y[0], z[0], o[0], x[1], y[1], z[1], o[1], x[2], y[2], z[2], o[2],
        ])
    }

    /// `first`, and then this.
    pub fn after(self, first: Self) -> Self {
        let (a, b) = (self.0, first.0);
        let mut out = [0.; 12];
        for r in 0..3 {
            for c in 0..4 {
                let own = if c == 3 { a[r * 4 + 3] } else { 0. };
                out[r * 4 + c] =
                    a[r * 4] * b[c] + a[r * 4 + 1] * b[4 + c] + a[r * 4 + 2] * b[8 + c] + own;
            }
        }
        Self(out)
    }

    pub fn moved(&self, p: V3) -> V3 {
        add(self.turned(p), self.origin(), 1.)
    }

    pub fn turned(&self, p: V3) -> V3 {
        let m = &self.0;
        [0, 4, 8].map(|r| m[r] * p[0] + m[r + 1] * p[1] + m[r + 2] * p[2])
    }

    pub fn origin(&self) -> V3 {
        [self.0[3], self.0[7], self.0[11]]
    }
}

/// How a face takes the light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coat {
    pub tone: f32,
    pub gloss: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub at: V3,
    pub way: V3,
    /// Where on the tape's cloth it lies, along and across.
    pub cloth: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub corners: [Corner; 3],
    pub coat: Coat,
    pub part: u8,
    pub on_cloth: bool,
}

const TAU: f32 = std::f32::consts::TAU;

/// What a thing is made of.
#[derive(Clone, Debug)]
pub struct Shape {
    pub faces: Vec<Face>,
    part: u8,
    coat: Coat,
}

/// A part of a way: a place, and the two ways a cut carried along it lies in.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub o: V3,
    pub x: V3,
    pub y: V3,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            part: 0,
            coat: Coat {
                tone: 0.8,
                gloss: 0.2,
            },
        }
    }
}

fn beside(a: V3) -> V3 {
    let other = if a[1].abs() < 0.9 {
        [0., 1., 0.]
    } else {
        [1., 0., 0.]
    };
    unit(cross(a, other))
}

impl Shape {
    pub fn of(&mut self, tone: f32, gloss: f32) -> &mut Self {
        self.coat = Coat { tone, gloss };
        self
    }

    pub fn toned(&mut self, tone: f32) -> &mut Self {
        self.coat.tone = tone;
        self
    }

    pub fn part(&mut self, part: usize) -> &mut Self {
        self.part = part as u8;
        self
    }

    fn push(&mut self, corners: [(V3, V3); 3]) {
        let corners = corners.map(|(at, way)| Corner {
            at,
            way,
            cloth: [0.; 2],
        });
        self.faces.push(Face {
            corners,
            coat: self.coat,
            part: self.part,
            on_cloth: false,
        });
    }

    pub fn cloth(&mut self, corners: [Corner; 3]) {
        self.faces.push(Face {
            corners,
            coat: self.coat,
            part: self.part,
            on_cloth: true,
        });
    }

    pub fn quad(&mut self, [a, b, c, d]: [(V3, V3); 4]) -> &mut Self {
        self.push([a, b, c]);
        self.push([a, c, d]);
        self
    }

    pub fn flat(&mut self, corners: [V3; 4], way: V3) -> &mut Self {
        self.quad(corners.map(|at| (at, way)))
    }

    pub fn triangle(&mut self, corners: [V3; 3], way: V3) -> &mut Self {
        self.push(corners.map(|at| (at, way)));
        self
    }

    /// A tube from `a` to `b`, closed at its ends.
    pub fn tube(&mut self, a: V3, b: V3, radii: [f32; 2], seg: usize) -> &mut Self {
        self.pipe(a, b, radii, seg, true)
    }

    pub fn pipe(&mut self, a: V3, b: V3, radii: [f32; 2], seg: usize, closed: bool) -> &mut Self {
        let along = unit(sub(b, a));
        let (u, back) = (beside(along), scaled(along, -1.));
        let v = cross(along, u);
        let out = |i: usize| {
            let (s, c) = (i as f32 / seg as f32 * TAU).sin_cos();
            add(scaled(u, c), v, s)
        };
        for i in 0..seg {
            let (p, q) = (out(i), out(i + 1));
            let (a0, a1) = (add(a, p, radii[0]), add(a, q, radii[0]));
            let (b0, b1) = (add(b, p, radii[1]), add(b, q, radii[1]));
            self.quad([(a0, p), (a1, q), (b1, q), (b0, p)]);
            if closed {
                self.triangle([a, a1, a0], back)
                    .triangle([b, b0, b1], along);
            }
        }
        self
    }

    /// Part of a thick ring about `axis`, from `radii[0]` to `radii[1]`, `wide` along the axis, between two angles counted from `up`.
    #[expect(clippy::too_many_arguments, reason = "a ring has this many measures")]
    pub fn arc(
        &mut self,
        o: V3,
        axis: V3,
        up: V3,
        radii: [f32; 2],
        wide: f32,
        [a0, a1]: [f32; 2],
        seg: usize,
    ) -> &mut Self {
        let w = unit(axis);
        let v = unit(add(up, w, -dot(up, w)));
        let u = cross(v, w);
        let out = |t: f32| add(scaled(v, t.cos()), u, t.sin());
        let (lo, hi) = (add(o, w, -wide / 2.), add(o, w, wide / 2.));
        let round = a1 - a0 > TAU - 0.01;
        let [r0, r1] = radii;
        for i in 0..seg {
            let at = |i: usize| out(a0 + (a1 - a0) * i as f32 / seg as f32);
            let (p, q) = (at(i), at(i + 1));
            let (n, m) = (scaled(p, -1.), scaled(q, -1.));
            self.quad([
                (add(lo, p, r1), p),
                (add(hi, p, r1), p),
                (add(hi, q, r1), q),
                (add(lo, q, r1), q),
            ]);
            if r0 > 0. {
                self.quad([
                    (add(lo, p, r0), n),
                    (add(hi, p, r0), n),
                    (add(hi, q, r0), m),
                    (add(lo, q, r0), m),
                ]);
            }
            for (from, way) in [(hi, w), (lo, scaled(w, -1.))] {
                let corners = [
                    add(from, p, r0),
                    add(from, p, r1),
                    add(from, q, r1),
                    add(from, q, r0),
                ];
                self.flat(corners, way);
            }
            let ends = [(i == 0, p), (i == seg - 1, q)];
            for (_, end) in ends.into_iter().filter(|(ends, _)| *ends && !round) {
                let corners = [
                    add(lo, end, r0),
                    add(hi, end, r0),
                    add(hi, end, r1),
                    add(lo, end, r1),
                ];
                self.flat(corners, cross(end, w));
            }
        }
        self
    }

    pub fn ring(
        &mut self,
        o: V3,
        axis: V3,
        up: V3,
        radii: [f32; 2],
        wide: f32,
        seg: usize,
    ) -> &mut Self {
        self.arc(o, axis, up, radii, wide, [0., TAU], seg)
    }

    pub fn cuboid(&mut self, o: V3, sides: V3) -> &mut Self {
        self.cuboid_in(Pose::STILL, o, sides)
    }

    pub fn cuboid_in(&mut self, pose: Pose, o: V3, sides: V3) -> &mut Self {
        for axis in 0..3 {
            let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
            for side in [-1., 1.] {
                let corner = |u: f32, v: f32| {
                    let mut p = o;
                    p[axis] += sides[axis] / 2. * side;
                    p[b] += sides[b] / 2. * u;
                    p[c] += sides[c] / 2. * v;
                    pose.moved(p)
                };
                let mut way = [0.; 3];
                way[axis] = side;
                let corners = [
                    corner(-1., -1.),
                    corner(1., -1.),
                    corner(1., 1.),
                    corner(-1., 1.),
                ];
                self.flat(corners, pose.turned(way));
            }
        }
        self
    }

    /// A bar with a square cut from one point to another.
    pub fn bar(&mut self, a: V3, b: V3, [w, d]: [f32; 2], up: V3) -> &mut Self {
        let y = unit(sub(b, a));
        let x = unit(cross(y, up));
        let pose = Pose::frame(x, y, cross(x, y), between(a, b, 0.5));
        self.cuboid_in(pose, [0.; 3], [w, length(sub(b, a)), d])
    }

    pub fn coil(&mut self, o: V3, r: f32, high: f32, turns: f32, wire: f32) -> &mut Self {
        let many = (turns * 14.).round() as usize;
        let at = |i: usize| {
            let along = i as f32 / many as f32;
            let (s, c) = (along * turns * TAU).sin_cos();
            [o[0] + r * c, o[1] + high * along, o[2] + r * s]
        };
        for i in 0..many {
            self.pipe(at(i), at(i + 1), [wire; 2], 5, false);
        }
        self
    }

    /// A cut carried once round a closed way.
    pub fn sweep(&mut self, way: &[Cut], cut: &[[f32; 2]]) -> &mut Self {
        let at = |f: &Cut, [x, y]: [f32; 2]| add(add(f.o, f.x, x), f.y, y);
        for (i, f) in way.iter().enumerate() {
            let g = &way[(i + 1) % way.len()];
            for (j, &p) in cut.iter().enumerate() {
                let q = cut[(j + 1) % cut.len()];
                let out = unit(add(scaled(f.x, q[1] - p[1]), f.y, p[0] - q[0]));
                self.flat([at(f, p), at(g, p), at(g, q), at(f, q)], out);
            }
        }
        self
    }

    /// A soft body: the skin of all points where `inside` is nought, below nought within, found on a grid of `step` in `room`.
    pub fn skin(&mut self, inside: &Soft, room: [[f32; 2]; 3], step: f32) -> &mut Self {
        let many = room.map(|[from, to]| ((to - from) / step).ceil() as usize + 1);
        let [nx, ny, nz] = many;
        let id = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
        let at = |i: f32, j: f32, k: f32| {
            [
                room[0][0] + i * step,
                room[1][0] + j * step,
                room[2][0] + k * step,
            ]
        };
        let mut depth = vec![0f32; nx * ny * nz];
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    depth[id(i, j, k)] = inside.at(at(i as f32, j as f32, k as f32));
                }
            }
        }
        let mut spots: Vec<Option<(V3, V3)>> = vec![None; depth.len()];
        for k in 0..nz - 1 {
            for j in 0..ny - 1 {
                for i in 0..nx - 1 {
                    let own: [f32; 8] = std::array::from_fn(|q| {
                        depth[id(i + (q & 1), j + (q >> 1 & 1), k + (q >> 2))]
                    });
                    let Some(p) = crossed(&own) else { continue };
                    let o = at(i as f32 + p[0], j as f32 + p[1], k as f32 + p[2]);
                    spots[id(i, j, k)] = Some((o, inside.way(o, step * 0.5)));
                }
            }
        }
        let mut close = |ids: [usize; 4]| {
            let [Some(a), Some(b), Some(c), Some(d)] = ids.map(|id| spots[id]) else {
                return;
            };
            self.quad([a, b, c, d]);
        };
        for k in 1..nz - 1 {
            for j in 1..ny - 1 {
                for i in 1..nx - 1 {
                    let own = depth[id(i, j, k)] < 0.;
                    if own != (depth[id(i + 1, j, k)] < 0.) {
                        close([
                            id(i, j - 1, k - 1),
                            id(i, j, k - 1),
                            id(i, j, k),
                            id(i, j - 1, k),
                        ]);
                    }
                    if own != (depth[id(i, j + 1, k)] < 0.) {
                        close([
                            id(i - 1, j, k - 1),
                            id(i, j, k - 1),
                            id(i, j, k),
                            id(i - 1, j, k),
                        ]);
                    }
                    if own != (depth[id(i, j, k + 1)] < 0.) {
                        close([
                            id(i - 1, j - 1, k),
                            id(i, j - 1, k),
                            id(i, j, k),
                            id(i - 1, j, k),
                        ]);
                    }
                }
            }
        }
        self
    }
}

const EDGES: [[usize; 2]; 12] = [
    [0, 1],
    [2, 3],
    [4, 5],
    [6, 7],
    [0, 2],
    [1, 3],
    [4, 6],
    [5, 7],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
];

/// Where in a small cube, from its eight corners' depths, the skin goes through it.
fn crossed(own: &[f32; 8]) -> Option<V3> {
    let (mut many, mut sum) = (0., [0f32; 3]);
    for [a, b] in EDGES {
        if (own[a] < 0.) == (own[b] < 0.) {
            continue;
        }
        let t = own[a] / (own[a] - own[b]);
        many += 1.;
        for (axis, sum) in sum.iter_mut().enumerate() {
            let on = |corner: usize| (corner >> axis & 1) as f32;
            *sum += on(a) + (on(b) - on(a)) * t;
        }
    }
    (many > 0.).then(|| scaled(sum, 1. / many))
}

/// What soft bodies are put together from.
#[derive(Clone, Debug)]
pub enum Soft {
    Egg {
        o: V3,
        radii: V3,
        leans: f32,
    },
    Drop {
        ends: [V3; 2],
        radii: [f32; 2],
        wide: f32,
    },
    Grown {
        by: f32,
        of: Vec<Soft>,
    },
}

impl Soft {
    pub fn egg(o: V3, radii: V3, leans: f32) -> Self {
        Self::Egg { o, radii, leans }
    }

    pub fn drop(a: V3, b: V3, radii: [f32; 2], wide: f32) -> Self {
        let ends = [a, b];
        Self::Drop { ends, radii, wide }
    }

    pub fn grown(by: f32, of: impl IntoIterator<Item = Soft>) -> Self {
        let of = of.into_iter().collect();
        Self::Grown { by, of }
    }

    fn at(&self, p: V3) -> f32 {
        match self {
            Self::Egg { o, radii, leans } => {
                let ((s, c), d) = (leans.sin_cos(), sub(p, *o));
                let least = radii[0].min(radii[1]).min(radii[2]);
                let way = [
                    (d[0] * c + d[1] * s) / radii[0],
                    (d[1] * c - d[0] * s) / radii[1],
                    d[2] / radii[2],
                ];
                let far = length(way);
                (far - 1.) * least * (0.6 + 0.4 * far.min(1.))
            }
            Self::Drop { ends, radii, wide } => {
                let d = sub(ends[1], ends[0]);
                let p = [
                    p[0] - ends[0][0],
                    p[1] - ends[0][1],
                    (p[2] - ends[0][2]) / wide,
                ];
                let d = [d[0], d[1], d[2] / wide];
                let whole = sub(ends[1], ends[0]);
                let t = (dot(p, d) / dot(whole, whole)).clamp(0., 1.);
                length(add(p, d, -t)) - (radii[0] + (radii[1] - radii[0]) * t)
            }
            Self::Grown { by, of } => {
                let mut depths = of.iter().map(|one| one.at(p));
                let first = depths.next().unwrap_or(f32::MAX);
                depths.fold(first, |m, n| {
                    let h = (by - (m - n).abs()).max(0.) / by;
                    m.min(n) - h * h * by * 0.25
                })
            }
        }
    }

    fn way(&self, o: V3, e: f32) -> V3 {
        unit(std::array::from_fn(|axis| {
            let (mut a, mut b) = (o, o);
            a[axis] += e;
            b[axis] -= e;
            self.at(a) - self.at(b)
        }))
    }
}

/// A smooth way through points.
pub fn through(points: &[V3], many: usize) -> Vec<V3> {
    let last = points.len() - 1;
    let mut out = Vec::with_capacity(last * many + 1);
    for i in 0..last {
        let [a, b, c, d] = [
            points[i.saturating_sub(1)],
            points[i],
            points[i + 1],
            points[(i + 2).min(last)],
        ];
        for j in 0..many {
            let t = j as f32 / many as f32;
            out.push(std::array::from_fn(|e| {
                0.5 * (2. * b[e]
                    + (c[e] - a[e]) * t
                    + (2. * a[e] - 5. * b[e] + 4. * c[e] - d[e]) * t * t
                    + (3. * b[e] - a[e] - 3. * c[e] + d[e]) * t * t * t)
            }));
        }
    }
    out.push(points[last]);
    out
}
