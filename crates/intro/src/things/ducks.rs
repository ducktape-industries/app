//! The ducks. One is a unit long, looks along x and stands at nought: a body, a neck with its head for each thing it does, legs, and
//! wings for those who open them. Everything soft in it is one skin grown out of eggs and drops.

use std::f32::consts::PI;

use crate::gpu::Gpu;
use crate::space::{Pose, Shape, Soft, V3, add, unit};
use crate::stage::{Mesh, Placed};

/// Where the neck turns.
const SEAT: V3 = [0.30, 0.47, 0.];

/// What a duck is printed as.
#[derive(Clone, Copy, Debug)]
pub struct Plumage {
    body: f32,
    bill: f32,
    eye: f32,
}

pub const WHITE: Plumage = Plumage {
    body: 0.93,
    bill: 0.80,
    eye: 0.02,
};
/// For where the page itself is white.
pub const INK: Plumage = Plumage {
    body: 0.05,
    bill: 0.22,
    eye: 0.95,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Neck {
    Up,
    Swim,
    Down,
    Tucked,
    Ahead,
}

struct Bent {
    way: [V3; 4],
    radii: [f32; 4],
    head: V3,
    leans: f32,
}

impl Neck {
    const ALL: [Self; 5] = [Self::Up, Self::Swim, Self::Down, Self::Tucked, Self::Ahead];

    const fn bent(self) -> Bent {
        match self {
            Self::Up => Bent {
                way: [
                    [0.24, 0.42, 0.],
                    [0.335, 0.56, 0.],
                    [0.345, 0.70, 0.],
                    [0.37, 0.82, 0.],
                ],
                radii: [0.155, 0.112, 0.082, 0.080],
                head: [0.395, 0.845, 0.],
                leans: -0.04,
            },
            Self::Swim => Bent {
                way: [
                    [0.24, 0.42, 0.],
                    [0.345, 0.54, 0.],
                    [0.340, 0.64, 0.],
                    [0.37, 0.74, 0.],
                ],
                radii: [0.155, 0.112, 0.085, 0.082],
                head: [0.395, 0.765, 0.],
                leans: -0.06,
            },
            Self::Down => Bent {
                way: [
                    [0.24, 0.42, 0.],
                    [0.42, 0.42, 0.],
                    [0.53, 0.32, 0.],
                    [0.58, 0.20, 0.],
                ],
                radii: [0.155, 0.105, 0.082, 0.080],
                head: [0.60, 0.165, 0.],
                leans: -1.05,
            },
            Self::Tucked => Bent {
                way: [
                    [0.24, 0.42, 0.],
                    [0.31, 0.55, 0.01],
                    [0.21, 0.63, 0.03],
                    [0.12, 0.62, 0.05],
                ],
                radii: [0.155, 0.110, 0.095, 0.090],
                head: [0.13, 0.625, 0.05],
                leans: PI - 0.12,
            },
            Self::Ahead => Bent {
                way: [
                    [0.24, 0.42, 0.],
                    [0.42, 0.46, 0.],
                    [0.56, 0.50, 0.],
                    [0.66, 0.52, 0.],
                ],
                radii: [0.150, 0.100, 0.078, 0.076],
                head: [0.70, 0.53, 0.],
                leans: -0.10,
            },
        }
    }
}

struct Head {
    skull: Soft,
    bill: Soft,
    eyes: [V3; 2],
}

/// A head at `o` that looks along an angle up from x, `k` times its size.
fn head(o: V3, leans: f32, k: f32) -> Head {
    let (s, c) = leans.sin_cos();
    let at = |x: f32, y: f32, z: f32| {
        [
            o[0] + (x * c - y * s) * k,
            o[1] + (x * s + y * c) * k,
            z * k,
        ]
    };
    let egg = |o: V3, radii: V3, leans: f32| Soft::egg(o, radii.map(|r| r * k), leans);
    Head {
        skull: Soft::grown(
            0.05 * k,
            [
                egg(o, [0.128, 0.108, 0.096], leans),
                egg(at(0.055, -0.028, 0.), [0.082, 0.066, 0.076], leans),
            ],
        ),
        bill: Soft::grown(
            0.02 * k,
            [
                egg(at(0.150, -0.030, 0.), [0.060, 0.044, 0.045], leans - 0.25),
                egg(at(0.235, -0.056, 0.), [0.092, 0.024, 0.046], leans - 0.12),
            ],
        ),
        eyes: [1., -1.].map(|z| at(0.058, 0.026, z * 0.088)),
    }
}

fn body(of: Plumage) -> Shape {
    let trunk = Soft::grown(
        0.10,
        [
            Soft::egg([0.02, 0.38, 0.], [0.42, 0.225, 0.225], 0.10),
            Soft::egg([0.24, 0.40, 0.], [0.20, 0.20, 0.195], 0.),
            Soft::egg([-0.16, 0.34, 0.], [0.30, 0.18, 0.19], 0.12),
            Soft::drop([-0.30, 0.42, 0.], [-0.60, 0.52, 0.], [0.10, 0.012], 1.5),
        ],
    );
    let folded = |z: f32| {
        Soft::grown(
            0.02,
            [
                Soft::egg([-0.04, 0.45, z * 0.185], [0.33, 0.125, 0.060], -0.10),
                Soft::drop(
                    [-0.20, 0.47, z * 0.175],
                    [-0.50, 0.515, z * 0.09],
                    [0.055, 0.008],
                    0.6,
                ),
            ],
        )
    };
    let whole = Soft::grown(0.016, [trunk, folded(1.), folded(-1.)]);
    let mut shape = Shape::default();
    let room = [[-0.68, 0.52], [0.10, 0.70], [-0.34, 0.34]];
    shape.of(of.body, 0.05).skin(&whole, room, 0.042);
    shape
}

fn eyes(shape: &mut Shape, of: Plumage, at: [V3; 2], r: f32) {
    for eye in at {
        shape
            .of(of.eye, 0.)
            .ring(eye, [0., 0., 1.], [0., 1., 0.], [0., r], 0.024, 8);
    }
}

fn neck(of: Plumage, bent: &Bent) -> Shape {
    let head = head(bent.head, bent.leans, 1.);
    let ends = |axis: usize, by: [f32; 2]| {
        let all = || bent.way.iter().chain([&bent.head]).map(|p| p[axis]);
        [
            all().fold(f32::MAX, f32::min) - by[0],
            all().fold(f32::MIN, f32::max) + by[1],
        ]
    };
    let room = [ends(0, [0.36, 0.34]), ends(1, [0.30; 2]), [-0.24, 0.24]];
    let drops = (0..3).map(|i| {
        let radii = [bent.radii[i], bent.radii[i + 1]];
        Soft::drop(bent.way[i], bent.way[i + 1], radii, 1.)
    });
    let skin = Soft::grown(0.085, drops.chain([head.skull]));
    let mut shape = Shape::default();
    shape.of(of.body, 0.05).skin(&skin, room, 0.034);
    shape.of(of.bill, 0.2).skin(&head.bill, room, 0.024);
    eyes(&mut shape, of, head.eyes, 0.025);
    shape
}

fn chick(of: Plumage) -> Shape {
    let head = head([0.25, 0.74, 0.], 0., 1.35);
    let down = Soft::grown(
        0.07,
        [
            Soft::egg([0., 0.36, 0.], [0.30, 0.235, 0.225], 0.12),
            Soft::egg([-0.24, 0.42, 0.], [0.13, 0.09, 0.10], 0.4),
        ],
    );
    let neck = Soft::drop([0.12, 0.46, 0.], [0.22, 0.68, 0.], [0.15, 0.12], 1.);
    let skin = Soft::grown(0.10, [down, neck, head.skull]);
    let mut shape = Shape::default();
    let room = [[-0.45, 0.60], [0.08, 1.0], [-0.32, 0.32]];
    shape.of(of.body, 0.).skin(&skin, room, 0.055);
    let room = [[0.2, 0.75], [0.5, 0.85], [-0.12, 0.12]];
    shape.of(of.bill, 0.1).skin(&head.bill, room, 0.03);
    eyes(&mut shape, of, head.eyes, 0.026);
    shape
}

fn leg(of: Plumage) -> Shape {
    let mut shape = Shape::default();
    shape
        .of(of.bill, 0.1)
        .tube([0., 0.24, 0.], [0.012, 0.03, 0.], [0.024, 0.017], 6);
    let web = [
        [-0.02, 0.022, 0.],
        [0.13, 0.012, -0.065],
        [0.155, 0.012, 0.],
        [0.13, 0.012, 0.065],
    ];
    shape.flat(web, [0., 1., 0.]);
    shape
}

/// A feather that lies along an angle, darker down one side.
fn plume(shape: &mut Shape, of: Plumage, o: V3, angle: f32, [long, wide]: [f32; 2], lifted: f32) {
    const RIM: [[f32; 2]; 4] = [[0., 0.5], [0.55, 0.62], [0.86, 0.46], [1., 0.02]];
    let along = [angle.cos(), 0., angle.sin()];
    let across = [-along[2], 0., along[0]];
    let at = |t: f32, k: f32| {
        let on = add(add(o, along, long * t), across, wide * k);
        add(on, [0., 1., 0.], lifted - 0.05 * t * t)
    };
    for (i, ends) in RIM.windows(2).enumerate() {
        let ([p, u], [q, v]) = (ends[0], ends[1]);
        let tilt = if i % 2 == 0 { 0.25 } else { -0.25 };
        let corners = [at(p, -u), at(p, u), at(q, v), at(q, -v)];
        shape.of(of.body, 0.).flat(corners, unit([0., 1., tilt]));
    }
    let side = [
        at(0.05, 0.46),
        at(0.05, 0.62),
        at(0.86, 0.50),
        at(0.86, 0.38),
    ];
    shape.of(0.42, 0.).flat(side, [0., 1., 0.]);
}

fn arm(of: Plumage) -> Shape {
    let mut shape = Shape::default();
    shape
        .of(of.body, 0.)
        .tube([0.02, 0., -0.03], [0.07, 0.02, 0.34], [0.060, 0.045], 10);
    for i in 0..9u8 {
        let (k, lifted) = (f32::from(i), 0.004 * f32::from(i % 2));
        let root = [0.05 - 0.02 * (8. - k) / 8., 0., 0.02 + 0.33 * k / 8.];
        let size = [0.36 + 0.01 * k, 0.060];
        plume(&mut shape, of, root, PI - 0.05 * k, size, lifted);
    }
    for i in 0..8u8 {
        let (k, lifted) = (f32::from(i), 0.004 * f32::from(i % 2));
        let root = [0.07, 0.022, 0.02 + 0.33 * k / 7.];
        plume(&mut shape, of, root, PI - 0.04 * k, [0.17, 0.056], lifted);
    }
    shape
}

fn hand(of: Plumage) -> Shape {
    let mut shape = Shape::default();
    shape
        .of(of.body, 0.)
        .tube([0.; 3], [0.02, 0., 0.26], [0.045, 0.018], 10);
    for i in 0..10u8 {
        let (k, lifted) = (f32::from(i) / 9., 0.005 * f32::from(i % 2));
        let angle = PI - 0.32 - 1.15 * k.powf(0.9);
        let size = [0.38 + 0.12 * (k * 2.4).sin(), 0.056];
        plume(
            &mut shape,
            of,
            [-0.01 * k, 0., 0.25 * k],
            angle,
            size,
            lifted,
        );
    }
    for i in 0..6u8 {
        let (k, lifted) = (f32::from(i) / 5., 0.004 * f32::from(i % 2));
        let root = [0.01, 0.018, 0.22 * k];
        plume(
            &mut shape,
            of,
            root,
            PI - 0.3 - 0.8 * k,
            [0.17, 0.05],
            lifted,
        );
    }
    shape
}

/// The parts every duck is put together from.
pub struct Ducks {
    body: Mesh,
    necks: [Mesh; 5],
    chick: Mesh,
    leg: Mesh,
    arm: Mesh,
    hand: Mesh,
}

/// What a duck does at a moment, and where it stands.
#[derive(Clone, Copy, Debug)]
pub struct Does {
    pub stand: Pose,
    pub feet: Pose,
    pub hip: f32,
    pub neck: Neck,
    pub turn: f32,
    pub nod: f32,
    pub legs: Option<[f32; 2]>,
    /// How far each half of a wing is raised.
    pub wings: Option<[f32; 2]>,
    pub spread: f32,
}

impl Does {
    pub fn at(stand: Pose, neck: Neck) -> Self {
        Self {
            stand,
            feet: stand,
            hip: -0.02,
            neck,
            turn: 0.,
            nod: 0.,
            legs: None,
            wings: None,
            spread: 0.,
        }
    }
}

pub fn stood(at: V3, yaw: f32, size: f32) -> Pose {
    let turned = Pose::turn([0., 1., 0.], yaw);
    Pose::at(at).after(turned).after(Pose::sized([size; 3]))
}

impl Ducks {
    pub fn new(gpu: &Gpu, of: Plumage) -> Self {
        let mesh = |shape: Shape| Mesh::new(gpu, &shape);
        Self {
            body: mesh(body(of)),
            necks: Neck::ALL.map(|own| mesh(neck(of, &own.bent()))),
            chick: mesh(chick(of)),
            leg: mesh(leg(of)),
            arm: mesh(arm(of)),
            hand: mesh(hand(of)),
        }
    }

    pub fn put<'a>(&'a self, does: &Does, scene: &mut Vec<Placed<'a>>) {
        let head = Pose::turn_about([0., 1., 0.], does.turn, SEAT).after(Pose::turn_about(
            [0., 0., 1.],
            does.nod,
            SEAT,
        ));
        scene.push(Placed::whole(&self.body, does.stand));
        let neck = &self.necks[does.neck as usize];
        scene.push(Placed::whole(neck, does.stand.after(head)));
        self.put_limbs(does, scene);
    }

    pub fn put_chick<'a>(&'a self, does: &Does, scene: &mut Vec<Placed<'a>>) {
        scene.push(Placed::whole(&self.chick, does.stand));
        self.put_limbs(does, scene);
    }

    fn put_limbs<'a>(&'a self, does: &Does, scene: &mut Vec<Placed<'a>>) {
        for (angle, z) in does.legs.iter().flatten().zip([-0.095, 0.095]) {
            let swung = Pose::turn_about([0., 0., 1.], *angle, [0., 0.26, 0.]);
            let on = does.feet.after(Pose::at([does.hip, 0., z])).after(swung);
            scene.push(Placed::whole(&self.leg, on));
        }
        let Some([upper, outer]) = does.wings else {
            return;
        };
        for side in [1., -1.] {
            let spread = Pose::turn([0., 0., 1.], does.spread).after(Pose::sized([1., 1., side]));
            let root = (does.stand)
                .after(Pose::at([0.10, 0.50, side * 0.13]))
                .after(spread);
            let arm = root.after(Pose::turn([1., 0., 0.], -upper));
            let bent = Pose::at([0.07, 0.02, 0.34]).after(Pose::turn([1., 0., 0.], -outer));
            scene.push(Placed::whole(&self.arm, arm));
            scene.push(Placed::whole(&self.hand, arm.after(bent)));
        }
    }
}
