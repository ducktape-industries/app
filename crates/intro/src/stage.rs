//! The light of a scene on a grid of cells: four samples a cell, one sun and its shadows, and still water that shows what is over it
//! upside down. How light a place is `light.wgsl` works out; here is what it is given.

use std::ops::Range;

use bytemuck::{NoUninit, Pod, Zeroable};
use wgpu::{
    AddressMode, BindingResource, Buffer, BufferUsages, ColorTargetState, CommandEncoder,
    CompareFunction, DepthBiasState, DepthStencilState, FilterMode, FragmentState, LoadOp,
    MultisampleState, Operations, PipelineCompilationOptions, RenderPass,
    RenderPassColorAttachment, RenderPassDepthStencilAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerDescriptor, StencilState, StoreOp, TextureFormat,
    TextureView, VertexAttribute, VertexBufferLayout, VertexState, VertexStepMode,
    vertex_attr_array,
};

use crate::gpu::{DEPTH, EMPTY, Gpu, Pipe, nearness, view};
use crate::space::{Coat, Face, Pose, Shape, V3, add, cross, dot, length, scaled, sub, unit};

/// How light a cell is, how much of it is covered, and how far off that is.
pub const LIGHT: TextureFormat = TextureFormat::Rgba16Float;
const SHADOWS: u32 = 1024;
const SAMPLES: u32 = 4;
/// Half of the thinnest line the grid can hold, in cells.
const THINNEST: f32 = 0.65;
const CLOTH: &[u8; 256 * 24] = include_bytes!("../assets/cloth-256x24.gray");

/// A shape the graphics processor has, the points of each of its parts together.
pub struct Mesh {
    points: Buffer,
    parts: Vec<Range<u32>>,
}

impl Mesh {
    pub fn new(gpu: &Gpu, shape: &Shape) -> Self {
        let many = shape.faces.iter().map(|face| usize::from(face.part) + 1);
        let mut points = Vec::with_capacity(shape.faces.len() * 3);
        let parts = (0..many.max().unwrap_or(0))
            .map(|part| {
                let from = points.len() as u32;
                let own = |face: &&Face| usize::from(face.part) == part;
                for face in shape.faces.iter().filter(own) {
                    let Coat { tone, gloss } = face.coat;
                    let on_cloth = f32::from(u8::from(face.on_cloth));
                    points.extend(face.corners.map(|corner| Point {
                        at: corner.at,
                        way: corner.way,
                        coat: [tone, gloss],
                        cloth: [corner.cloth[0], corner.cloth[1], on_cloth],
                    }));
                }
                from..points.len() as u32
            })
            .collect();
        let bytes = bytemuck::cast_slice(&points);
        Self {
            points: gpu.buffer("shape", bytes, BufferUsages::VERTEX),
            parts,
        }
    }
}

/// A shape in a scene, and where each part of it stands.
pub struct Placed<'a> {
    pub shape: &'a Mesh,
    pub parts: Vec<Pose>,
}

impl<'a> Placed<'a> {
    pub fn whole(shape: &'a Mesh, stands: Pose) -> Self {
        Self {
            shape,
            parts: vec![stands],
        }
    }
}

/// A thin round thing through places: a wire, a chain's link.
pub struct Line {
    pub at: Vec<V3>,
    pub r: f32,
    pub coat: Coat,
}

/// One end of a piece of a band: its middle, half its width as a way, and the way it faces.
#[derive(Clone, Copy)]
pub struct Rung {
    pub at: V3,
    pub half: V3,
    pub way: V3,
}

pub struct Band {
    pub at: Vec<Rung>,
    pub coat: Coat,
}

/// Someone on the water: where, and which way they go.
#[derive(Clone, Copy)]
pub struct Swimmer {
    pub at: [f32; 2],
    pub way: [f32; 2],
}

pub struct Water<'a> {
    pub shape: &'a Mesh,
    /// Which of the scene's shapes are seen in it.
    pub mirrors: Range<usize>,
    pub swimmers: Vec<Swimmer>,
    pub time: f32,
    pub thick: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub from: V3,
    pub at: V3,
    pub fov: f32,
    /// How the picture is moved to have the thing in its middle.
    pub shift: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct Sun {
    pub way: V3,
    pub fill: f32,
    /// How what turns away from the eye is set off: lit when above nought, else darkened.
    pub edge: f32,
    /// How far from `middle` shadows fall.
    pub reach: f32,
    pub middle: V3,
}

pub struct Scene<'a> {
    pub placed: Vec<Placed<'a>>,
    pub lines: Vec<Line>,
    pub bands: Vec<Band>,
    pub water: Option<Water<'a>>,
    pub view: View,
    pub sun: Sun,
}

/// From places to the picture, a row for each of across, down and away, in places of the picture times how far away.
#[derive(Clone, Copy, Debug)]
pub struct Lens([[f32; 4]; 3]);

impl Lens {
    pub fn new(view: &View, cols: f32, rows: f32) -> Self {
        let back = unit(sub(view.from, view.at));
        let across = unit(cross([0., 1., 0.], back));
        let up = cross(back, across);
        let row = |way: V3| [way[0], way[1], way[2], -dot(way, view.from)];
        let (x, y, away) = (row(across), row(up), row(scaled(back, -1.)));
        let near = 1. / (view.fov / 2.).tan();
        let [sx, sy] = view.shift;
        let of = |size: f32, own: [f32; 4], by: f32, shift: f32| {
            std::array::from_fn(|i| size * 0.5 * (own[i] * by + away[i] * (1. - shift)))
        };
        Self([
            of(cols, x, near * rows / cols, sx),
            of(rows, y, -near, -sy),
            away,
        ])
    }

    /// The same as the rows of a matrix that ends in what a screen clips by, of which what is nearer than `near` is cut off.
    fn clips(&self, [cols, rows]: [f32; 2], near: f32) -> [[f32; 4]; 4] {
        let [x, y, away] = self.0;
        [
            std::array::from_fn(|i| x[i] * 2. / cols - away[i]),
            std::array::from_fn(|i| away[i] - y[i] * 2. / rows),
            [0., 0., 0., near],
            away,
        ]
    }

    pub fn seen(&self, p: V3) -> V3 {
        (self.0).map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3])
    }
}

/// How far the eye must stand off for all of `points` to be seen, and how the picture is moved to have them in its middle.
pub fn stand(
    points: &[V3],
    at: V3,
    way: V3,
    fov: f32,
    [cols, rows]: [f32; 2],
    room: f32,
) -> (f32, [f32; 2]) {
    let (mut far, mut shift) = (4., [0.; 2]);
    for _ in 0..24 {
        let view = View {
            from: add(at, way, far),
            at,
            fov,
            shift: [0.; 2],
        };
        let lens = Lens::new(&view, 2., 2.);
        let near = cols / rows;
        let mut ends = [[f32::MAX, f32::MIN]; 2];
        for &p in points {
            let [x, y, w] = lens.seen(p);
            let on = [(x / w - 1.) / near, 1. - y / w];
            for (end, on) in ends.iter_mut().zip(on) {
                *end = [end[0].min(on), end[1].max(on)];
            }
        }
        let most = ends.map(|[a, b]| b - a);
        let most = most[0].max(most[1]) / 2. / room;
        shift = ends.map(|[a, b]| (a + b) / 2.);
        far *= 1. + (most - 1.) * 0.8;
    }
    (far, shift)
}

/// A point of a face as the shaders read it.
#[repr(C)]
#[derive(Clone, Copy, NoUninit)]
struct Point {
    at: V3,
    way: V3,
    coat: [f32; 2],
    cloth: V3,
}

const POINT: [VertexAttribute; 4] =
    vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x3];
const POSE: [VertexAttribute; 3] =
    vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4];

const fn buffer<T>(
    step_mode: VertexStepMode,
    attributes: &[VertexAttribute],
) -> Option<VertexBufferLayout<'_>> {
    Some(VertexBufferLayout {
        array_stride: size_of::<T>() as u64,
        step_mode,
        attributes,
    })
}

const CORNER: [Option<VertexBufferLayout>; 2] = [
    buffer::<Point>(VertexStepMode::Vertex, &POINT),
    buffer::<Pose>(VertexStepMode::Instance, &POSE),
];

/// A scene as `light.wgsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Told {
    eye: [[f32; 4]; 4],
    sun: [[f32; 4]; 4],
    stands: [f32; 4],
    ray: [f32; 4],
    edge: f32,
    lifted: f32,
    thick: f32,
    swim: u32,
    swimmers: [[f32; 4]; 8],
}

fn with([x, y, z]: V3, w: f32) -> [f32; 4] {
    [x, y, z, w]
}

impl Sun {
    /// Where its own picture has each place, and how far from it that is, all of it from -1 to 1 but the last, which is from nought.
    fn clips(&self) -> [[f32; 4]; 4] {
        let (ray, deep) = (unit(self.way), self.reach * 6.);
        let from = add(self.middle, ray, self.reach * 3.);
        let across = unit(cross([0., 1., 0.], ray));
        let up = cross(ray, across);
        let on = |way: V3, k: f32| with(scaled(way, k), -dot(way, from) * k);
        [
            on(across, 1. / self.reach),
            on(up, -1. / self.reach),
            on(ray, -1. / deep),
            [0., 0., 0., 1.],
        ]
    }
}

fn told(scene: &Scene, size: [f32; 2]) -> Told {
    let View { from, at, .. } = scene.view;
    let near = (length(sub(from, at)) * 0.1).max(0.1);
    let water = scene.water.as_ref();
    let mut swimmers = [[0.; 4]; 8];
    let swim = water.map_or(&[][..], |water| &water.swimmers[..]);
    for (to, one) in swimmers.iter_mut().zip(swim) {
        *to = [one.at[0], one.at[1], one.way[0], one.way[1]];
    }
    Told {
        eye: Lens::new(&scene.view, size[0], size[1]).clips(size, near),
        sun: scene.sun.clips(),
        stands: with(from, water.map_or(0., |water| water.time)),
        ray: with(unit(scene.sun.way), scene.sun.fill),
        edge: scene.sun.edge,
        lifted: scene.sun.reach * 0.004,
        thick: water.map_or(1., |water| water.thick),
        swim: swim.len().min(swimmers.len()) as u32,
        swimmers,
    }
}

/// A line faces the eye, takes the light as if it were round, and is never thinner than `thin` for each step it is away.
fn string(shape: &mut Shape, line: &Line, from: V3, thin: f32) {
    let at = &line.at;
    let last = at.len() - 1;
    shape.of(line.coat.tone, line.coat.gloss);
    let edge = |i: usize| {
        let along = sub(at[(i + 1).min(last)], at[i.saturating_sub(1)]);
        let to_eye = sub(from, at[i]);
        let r = line.r.max(thin * length(to_eye));
        let eye = unit(to_eye);
        let x = unit(cross(along, eye));
        let half = scaled(eye, 0.5);
        [
            (add(at[i], x, r), add(half, x, 1.)),
            (add(at[i], x, -r), add(half, x, -1.)),
        ]
    };
    let mut before = edge(0);
    for i in 1..=last {
        let now = edge(i);
        shape.quad([before[0], before[1], now[1], now[0]]);
        before = now;
    }
}

fn wind(shape: &mut Shape, band: &Band) {
    shape.of(band.coat.tone, band.coat.gloss);
    for ends in band.at.windows(2) {
        let edge = |rung: &Rung, side: f32| (add(rung.at, rung.half, side), rung.way);
        let [near, far] = [&ends[0], &ends[1]];
        shape.quad([
            edge(near, 1.),
            edge(near, -1.),
            edge(far, -1.),
            edge(far, 1.),
        ]);
    }
}

/// Which part of which shape stands where.
struct Drawn<'a> {
    points: &'a Buffer,
    range: Range<u32>,
    pose: u32,
}

fn draw(pass: &mut RenderPass, poses: &Buffer, parts: &[Drawn]) {
    pass.set_vertex_buffer(1, poses.slice(..));
    for part in parts {
        pass.set_vertex_buffer(0, part.points.slice(..));
        pass.draw(part.range.clone(), part.pose..part.pose + 1);
    }
}

/// Works out the light of scenes on one grid, and keeps what it needs for that.
pub struct Stage {
    gpu: Gpu,
    size: [u32; 2],
    casts: Pipe,
    upright: Pipe,
    upside_down: Pipe,
    water: Pipe,
    shadow: TextureView,
    samples: TextureView,
    depth: TextureView,
    mirror: TextureView,
    light: TextureView,
    nearer: Sampler,
    evenly: Sampler,
    cloth: TextureView,
}

impl Stage {
    pub fn new(gpu: &Gpu, size: [u32; 2]) -> Self {
        let module = gpu.module("light", include_str!("light.wgsl"));
        let piped = |vertex, fragment: Option<&'static str>, depth: DepthStencilState| {
            let samples = if fragment.is_some() { SAMPLES } else { 1 };
            let module = module.clone();
            gpu.pipe(move |device| {
                let targets = [Some(ColorTargetState::from(LIGHT))];
                device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(fragment.unwrap_or(vertex)),
                    layout: None,
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        compilation_options: PipelineCompilationOptions::default(),
                        buffers: &CORNER,
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: Some(depth),
                    multisample: MultisampleState {
                        count: samples,
                        ..MultisampleState::default()
                    },
                    fragment: fragment.map(|fragment| FragmentState {
                        module: &module,
                        entry_point: Some(fragment),
                        compilation_options: PipelineCompilationOptions::default(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            })
        };
        let depth = |writes: bool, compare: CompareFunction, slope_scale: f32| DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(writes),
            depth_compare: Some(compare),
            stencil: StencilState::default(),
            bias: DepthBiasState {
                slope_scale,
                ..DepthBiasState::default()
            },
        };
        let nearest = || depth(true, CompareFunction::Greater, 0.);
        let between = |compare, address_mode_u| SamplerDescriptor {
            address_mode_u,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            compare,
            ..SamplerDescriptor::default()
        };
        let nearer = between(Some(CompareFunction::LessEqual), AddressMode::ClampToEdge);
        let evenly = between(None, AddressMode::Repeat);
        Self {
            casts: piped("over", None, depth(true, CompareFunction::Less, 1.5)),
            upright: piped("upright", Some("lit"), nearest()),
            upside_down: piped("upside_down", Some("lit"), nearest()),
            water: piped(
                "upright",
                Some("water"),
                depth(false, CompareFunction::Always, 0.),
            ),
            shadow: view(&gpu.texture("shadow", [SHADOWS; 2], DEPTH)),
            samples: gpu.passing("samples", size, LIGHT, SAMPLES),
            depth: gpu.passing("depth", size, DEPTH, SAMPLES),
            mirror: view(&gpu.texture("mirror", size, LIGHT)),
            light: view(&gpu.texture("light", size, LIGHT)),
            nearer: gpu.device.create_sampler(&nearer),
            evenly: gpu.device.create_sampler(&evenly),
            cloth: gpu.grays("cloth", [256, 24], 1, CLOTH),
            gpu: gpu.clone(),
            size,
        }
    }

    /// What was lit last.
    pub fn lit(&self) -> &TextureView {
        &self.light
    }

    fn lights(
        &self,
        encoder: &mut CommandEncoder,
        into: &TextureView,
        by: impl FnOnce(&mut RenderPass),
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &self.samples,
                depth_slice: None,
                resolve_target: Some(into),
                ops: Operations {
                    load: EMPTY,
                    store: StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(nearness(&self.depth)),
            ..RenderPassDescriptor::default()
        });
        by(&mut pass);
    }

    /// Lights a scene.
    pub fn light(&self, encoder: &mut CommandEncoder, scene: &Scene) {
        let gpu = &self.gpu;
        let size = self.size.map(|side| side as f32);
        let mut loose = Shape::default();
        let thin = THINNEST * 2. * (scene.view.fov / 2.).tan() / size[1];
        for line in scene.lines.iter().filter(|line| line.at.len() > 1) {
            string(&mut loose, line, scene.view.from, thin);
        }
        for band in &scene.bands {
            wind(&mut loose, band);
        }
        let loose = Mesh::new(gpu, &loose);
        let mut poses = vec![Pose::STILL];
        let mut parts = Vec::new();
        let mut starts = Vec::with_capacity(scene.placed.len() + 1);
        for placed in &scene.placed {
            starts.push(parts.len());
            for (part, range) in placed.shape.parts.iter().enumerate() {
                let pose = placed.parts.get(part).map_or(0, |pose| {
                    poses.push(*pose);
                    poses.len() as u32 - 1
                });
                parts.push(Drawn {
                    points: &placed.shape.points,
                    range: range.clone(),
                    pose,
                });
            }
        }
        starts.push(parts.len());
        parts.extend(loose.parts.iter().map(|range| Drawn {
            points: &loose.points,
            range: range.clone(),
            pose: 0,
        }));
        let poses = gpu.buffer("poses", bytemuck::cast_slice(&poses), BufferUsages::VERTEX);
        let told = gpu.uniform("scene", &told(scene, size));
        let told = || told.as_entire_binding();

        let mut sun = encoder.begin_render_pass(&RenderPassDescriptor {
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &self.shadow,
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(1.),
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..RenderPassDescriptor::default()
        });
        gpu.give(&mut sun, &self.casts, &[(0, told())]);
        draw(&mut sun, &poses, &parts);
        drop(sun);

        let lamp = [
            (0, told()),
            (1, BindingResource::TextureView(&self.shadow)),
            (2, BindingResource::Sampler(&self.nearer)),
            (3, BindingResource::TextureView(&self.cloth)),
            (4, BindingResource::Sampler(&self.evenly)),
        ];
        if let Some(water) = &scene.water {
            let mirrored = &parts[starts[water.mirrors.start]..starts[water.mirrors.end]];
            self.lights(encoder, &self.mirror, |pass| {
                gpu.give(pass, &self.upside_down, &lamp);
                draw(pass, &poses, mirrored);
            });
        }
        self.lights(encoder, &self.light, |pass| {
            if let Some(water) = &scene.water {
                let mirror = BindingResource::TextureView(&self.mirror);
                gpu.give(pass, &self.water, &[(0, told()), (5, mirror)]);
                let lake = water.shape.parts.iter().map(|range| Drawn {
                    points: &water.shape.points,
                    range: range.clone(),
                    pose: 0,
                });
                draw(pass, &poses, &lake.collect::<Vec<_>>());
            }
            gpu.give(pass, &self.upright, &lamp);
            draw(pass, &poses, &parts);
        });
    }
}
