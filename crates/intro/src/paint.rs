//! Kinds and blocks as a picture: every point is some of the ink over the page. `paper.wgsl` says which.

use bytemuck::{Pod, Zeroable};
use wgpu::{
    BindingResource, Buffer, Color, CommandEncoder, LoadOp, TextureFormat, TextureView,
    VertexAttribute, VertexBufferLayout, VertexStepMode, vertex_attr_array,
};

use crate::gpu::{DEPTH, EMPTY, Gpu, Pipe, filling};
use crate::things::Grid;
use crate::turn::Flies;

/// What a picture is painted into, in the byte order screens take.
pub const PICTURE: TextureFormat = TextureFormat::Bgra8Unorm;

/// Now and then the words of one whole tile are others, this many points each way.
const TILE: f32 = 16.;
const OTHERS_FOR: i64 = 6;

/// All of it as `paper.wgsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Told {
    page: [f32; 4],
    ink: [f32; 4],
    size: [f32; 2],
    dots: i32,
    fine: f32,
    tile: i32,
    turn: i32,
    at: f32,
    unseen: f32,
}

/// What is painted on, and with what.
pub struct Paper {
    gpu: Gpu,
    told: Told,
    standing: Pipe,
    stacking: Pipe,
    turning: Pipe,
    trailing: Pipe,
    near: TextureView,
}

/// Blocks on their way out of one figure and into another.
pub struct Flight {
    pub blocks: Buffer,
    pub many: u32,
    /// The share of them that is not seen on its way.
    pub unseen: f32,
}

const FLIES: [VertexAttribute; 3] =
    vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
const FLYING: [Option<VertexBufferLayout>; 1] = [Some(VertexBufferLayout {
    array_stride: size_of::<Flies>() as u64,
    step_mode: VertexStepMode::Instance,
    attributes: &FLIES,
})];

impl Paper {
    /// The page and the ink are red, green, blue.
    pub fn new(gpu: &Gpu, grid: &Grid, page: [u8; 3], ink: [u8; 3]) -> Self {
        let module = gpu.module("paper", include_str!("paper.wgsl"));
        let flying = |vertex| gpu.filler(&module, [vertex, "flown"], &FLYING, PICTURE, true);
        let points = [grid.cols, grid.rows].map(|side| (side * grid.dots) as u32);
        let color = |[r, g, b]: [u8; 3]| [r, g, b, 255].map(|much| f32::from(much) / 255.);
        Self {
            standing: gpu.filler(&module, ["everywhere", "standing"], &[], PICTURE, false),
            stacking: flying("stacking"),
            turning: flying("turning"),
            trailing: flying("trailing"),
            near: gpu.passing("near", points, DEPTH, 1),
            told: Told {
                page: color(page),
                ink: color(ink),
                size: [grid.cols, grid.rows].map(|side| side as f32),
                dots: grid.dots as i32,
                fine: grid.fine,
                tile: (TILE * grid.fine).round() as i32,
                turn: -1,
                at: 0.,
                unseen: 0.,
            },
            gpu: gpu.clone(),
        }
    }

    /// A figure that stands. `beat` changes some of its words, and none keeps them.
    pub fn standing(
        &self,
        encoder: &mut CommandEncoder,
        into: &TextureView,
        kinds: &TextureView,
        sheets: &TextureView,
        beat: Option<i64>,
    ) {
        let turn = beat.map_or(-1, |beat| beat.div_euclid(OTHERS_FOR) as i32);
        let told = self.gpu.uniform("paper", &Told { turn, ..self.told });
        let reads = [
            (0, told.as_entire_binding()),
            (1, BindingResource::TextureView(kinds)),
            (2, BindingResource::TextureView(sheets)),
        ];
        let mut pass = filling(encoder, into, None, EMPTY);
        self.gpu.give(&mut pass, &self.standing, &reads);
        pass.draw(0..3, 0..1);
    }

    /// Blocks on their way, `at` seconds after they set out: out of nowhere, or out of one figure into another, of which each has its
    /// own sheets.
    pub fn flying(
        &self,
        encoder: &mut CommandEncoder,
        into: &TextureView,
        flight: &Flight,
        [sheets, after]: [&TextureView; 2],
        (stacks, at): (bool, f32),
    ) {
        let told = Told {
            at,
            unseen: flight.unseen,
            ..self.told
        };
        let told = self.gpu.uniform("paper", &told);
        let reads = [
            (0, told.as_entire_binding()),
            (2, BindingResource::TextureView(sheets)),
            (3, BindingResource::TextureView(after)),
        ];
        let [r, g, b, a] = self.told.page.map(f64::from);
        let page = LoadOp::Clear(Color { r, g, b, a });
        let mut pass = filling(encoder, into, Some(&self.near), page);
        if flight.many == 0 {
            return;
        }
        let ways = if stacks {
            vec![&self.stacking]
        } else {
            vec![&self.trailing, &self.turning]
        };
        for flying in ways {
            self.gpu.give(&mut pass, flying, &reads);
            pass.set_vertex_buffer(0, flight.blocks.slice(..));
            pass.draw(0..4, 0..flight.many);
        }
    }
}
