//! The graphics processor as the figures use it: textures, and passes that fill one out of others.
//!
//! Work is waited for until it is done (`Gpu::finishes`), on every backend. One wait of wgpu's on OpenGL ends after two seconds, even one that names no end, and a processor that draws in software on a busy machine can take longer; asked again, it goes on. OpenGL says that all work is done once its context is lost, so this ends there too.

use std::ops::Deref;
use std::panic::resume_unwind;
use std::pin::pin;
use std::sync::LazyLock;
use std::task::{Context, Poll, Waker};
use std::thread;

use wgpu::util::{BufferInitDescriptor, DeviceExt, TextureDataOrder};
use wgpu::{
    Backend, BindGroupDescriptor, BindGroupEntry, BindingResource, Buffer, BufferDescriptor,
    BufferUsages, COPY_BYTES_PER_ROW_ALIGNMENT, Color, ColorTargetState, CommandEncoder,
    CommandEncoderDescriptor, CompareFunction, DepthBiasState, DepthStencilState, Device, Error,
    ErrorFilter, Extent3d, FragmentState, LoadOp, MapMode, MultisampleState, Operations,
    PipelineCompilationOptions, PollError, PollType, PrimitiveState, Queue, RenderPass,
    RenderPassColorAttachment, RenderPassDepthStencilAttachment, RenderPassDescriptor,
    RenderPipeline, RenderPipelineDescriptor, ShaderModule, ShaderModuleDescriptor, ShaderSource,
    StencilState, StoreOp, SubmissionIndex, TexelCopyBufferInfo, TexelCopyBufferLayout, Texture,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor, VertexBufferLayout, VertexState,
};

/// A device to draw with, and the queue its work goes into.
#[derive(Clone, Debug)]
pub struct Gpu {
    pub device: Device,
    pub queue: Queue,
}

/// A pipeline, there once it is used. A driver takes a tenth of a second for each it never met before, which on a new device is all of
/// them, so each is made on a thread of its own from when it is asked for, and nobody waits for one that nothing uses yet. OpenGL has
/// one context, which only one thread has at a time: there each is made as it is first used. What the device refuses to make it refuses
/// again to whoever uses it.
pub struct Pipe(LazyLock<RenderPipeline, Box<dyn FnOnce() -> RenderPipeline + Send>>);

impl Deref for Pipe {
    type Target = RenderPipeline;

    fn deref(&self) -> &RenderPipeline {
        &self.0
    }
}

/// What something is made anew from: whatever is there already, or one flat value.
pub const OVER: LoadOp<Color> = LoadOp::Load;
pub const EMPTY: LoadOp<Color> = LoadOp::Clear(Color::TRANSPARENT);

/// How near something is, from nought at the farthest.
pub const DEPTH: TextureFormat = TextureFormat::Depth32Float;

fn extent([wide, tall]: [u32; 2], layers: u32) -> Extent3d {
    Extent3d {
        width: wide,
        height: tall,
        depth_or_array_layers: layers,
    }
}

pub fn view(texture: &Texture) -> TextureView {
    texture.create_view(&TextureViewDescriptor::default())
}

fn described(
    name: &'static str,
    size: Extent3d,
    format: TextureFormat,
    samples: u32,
    usage: TextureUsages,
) -> TextureDescriptor<'static> {
    TextureDescriptor {
        label: Some(name),
        size,
        mip_level_count: 1,
        sample_count: samples,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

impl Gpu {
    /// What some work on the device comes to, or why the device refused any of it. All that is asked of one goes through here: an
    /// error that nobody takes is the end of the app, or a frame less of what it draws on the same device.
    pub fn tries<T>(&self, work: impl FnOnce() -> T) -> Result<T, Error> {
        match self.watches(work) {
            (_, Some(error)) => Err(error),
            (done, None) => Ok(done),
        }
    }

    /// What some work on the device comes to, and the first thing the device refused of it. It hears only of what this thread asked.
    fn watches<T>(&self, work: impl FnOnce() -> T) -> (T, Option<Error>) {
        let kinds = [
            ErrorFilter::Validation,
            ErrorFilter::OutOfMemory,
            ErrorFilter::Internal,
        ];
        let scopes = kinds.map(|kind| self.device.push_error_scope(kind));
        let done = work();
        let mut cx = Context::from_waker(Waker::noop());
        let refused = scopes.into_iter().rev().map(|scope| {
            let told = pin!(scope.pop()).poll(&mut cx);
            match told {
                Poll::Ready(error) => error,
                Poll::Pending => None,
            }
        });
        let refused: Vec<Option<Error>> = refused.collect();
        (done, refused.into_iter().flatten().next())
    }

    pub fn pipe(&self, makes: impl FnOnce(&Device) -> RenderPipeline + Send + 'static) -> Pipe {
        let gpu = self.clone();
        Pipe(LazyLock::new(match self.device.adapter_info().backend {
            Backend::Gl => Box::new(move || makes(&gpu.device)),
            _ => {
                let made = thread::spawn(move || gpu.watches(|| makes(&gpu.device)).0);
                Box::new(move || made.join().unwrap_or_else(|panic| resume_unwind(panic)))
            }
        }))
    }

    /// A texture that passes fill and read, and that can be copied.
    pub fn texture(&self, name: &'static str, size: [u32; 2], format: TextureFormat) -> Texture {
        let usage = TextureUsages::RENDER_ATTACHMENT
            | TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_SRC
            | TextureUsages::COPY_DST;
        self.device
            .create_texture(&described(name, extent(size, 1), format, 1, usage))
    }

    /// A texture that lasts for one pass alone, with some samples a place.
    pub fn passing(
        &self,
        name: &'static str,
        size: [u32; 2],
        format: TextureFormat,
        samples: u32,
    ) -> TextureView {
        let usage = TextureUsages::RENDER_ATTACHMENT;
        let of = described(name, extent(size, 1), format, samples, usage);
        view(&self.device.create_texture(&of))
    }

    /// Bytes a shader reads a share of ink from, one layer after another.
    pub fn grays(
        &self,
        name: &'static str,
        size: [u32; 2],
        layers: u32,
        bytes: &[u8],
    ) -> TextureView {
        let (size, usage) = (extent(size, layers), TextureUsages::TEXTURE_BINDING);
        let of = described(name, size, TextureFormat::R8Unorm, 1, usage);
        let order = TextureDataOrder::LayerMajor;
        view(&(self.device).create_texture_with_data(&self.queue, &of, order, bytes))
    }

    pub fn module(&self, name: &str, source: &'static str) -> ShaderModule {
        self.device.create_shader_module(ShaderModuleDescriptor {
            label: Some(name),
            source: ShaderSource::Wgsl(source.into()),
        })
    }

    pub fn buffer(&self, name: &str, bytes: &[u8], usage: BufferUsages) -> Buffer {
        self.device.create_buffer_init(&BufferInitDescriptor {
            label: Some(name),
            contents: bytes,
            usage,
        })
    }

    pub fn uniform(&self, name: &str, of: &impl bytemuck::NoUninit) -> Buffer {
        self.buffer(name, bytemuck::bytes_of(of), BufferUsages::UNIFORM)
    }

    /// What fills `format`: a vertex and a fragment of one module, each by its name. With `near` what is nearer stays, and of what is
    /// as near the later.
    pub fn filler(
        &self,
        module: &ShaderModule,
        [vertex, fragment]: [&'static str; 2],
        buffers: &'static [Option<VertexBufferLayout<'static>>],
        format: TextureFormat,
        near: bool,
    ) -> Pipe {
        let corners = wgpu::PrimitiveTopology::TriangleStrip;
        let module = module.clone();
        self.pipe(move |device| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fragment),
                layout: None,
                vertex: VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: PipelineCompilationOptions::default(),
                    buffers,
                },
                primitive: PrimitiveState {
                    topology: corners,
                    ..PrimitiveState::default()
                },
                depth_stencil: near.then(|| DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(CompareFunction::GreaterEqual),
                    stencil: StencilState::default(),
                    bias: DepthBiasState::default(),
                }),
                multisample: MultisampleState::default(),
                fragment: Some(FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: PipelineCompilationOptions::default(),
                    targets: &[Some(ColorTargetState::from(format))],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Gives a pass what its shaders read, each by its number.
    pub fn give(
        &self,
        pass: &mut RenderPass,
        pipeline: &RenderPipeline,
        reads: &[(u32, BindingResource)],
    ) {
        let entries: Vec<BindGroupEntry> = (reads.iter())
            .map(|(binding, resource)| BindGroupEntry {
                binding: *binding,
                resource: resource.clone(),
            })
            .collect();
        let group = self.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
    }

    pub fn finishes(&self, submission_index: Option<SubmissionIndex>) -> bool {
        let waits = PollType::Wait {
            submission_index,
            timeout: None,
        };
        loop {
            match self.device.poll(waits.clone()) {
                Err(PollError::Timeout) => {}
                done => return done.is_ok(),
            }
        }
    }

    /// A texture with one byte a place, row after row, once all work so far is done. It has nothing if the device is gone.
    pub fn read(&self, texture: &Texture) -> Vec<u8> {
        let size = texture.size();
        let row = size.width.next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: Some("read"),
            size: u64::from(row) * u64::from(size.height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder =
            (self.device).create_command_encoder(&CommandEncoderDescriptor::default());
        let into = TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        };
        encoder.copy_texture_to_buffer(texture.as_image_copy(), into, size);
        let work = self.queue.submit([encoder.finish()]);
        buffer.map_async(MapMode::Read, .., |_| {});
        let done = self.finishes(work);
        let bytes = done.then(|| buffer.get_mapped_range(..).ok()).flatten();
        let Some(bytes) = bytes else {
            return Vec::new();
        };
        let rows = bytes.chunks_exact(row as usize);
        rows.flat_map(|row| &row[..size.width as usize])
            .copied()
            .collect()
    }
}

/// How near what one pass draws is, which nobody asks after it.
pub fn nearness(view: &TextureView) -> RenderPassDepthStencilAttachment<'_> {
    RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(Operations {
            load: LoadOp::Clear(0.),
            store: StoreOp::Discard,
        }),
        stencil_ops: None,
    }
}

/// Begins to fill one texture, with what is nearest where `near` is there to keep that.
pub fn filling<'a>(
    encoder: &'a mut CommandEncoder,
    into: &TextureView,
    near: Option<&TextureView>,
    load: LoadOp<Color>,
) -> RenderPass<'a> {
    encoder.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &[Some(RenderPassColorAttachment {
            view: into,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load,
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: near.map(nearness),
        ..RenderPassDescriptor::default()
    })
}

pub fn copy(encoder: &mut CommandEncoder, from: &Texture, to: &Texture) {
    encoder.copy_texture_to_texture(from.as_image_copy(), to.as_image_copy(), from.size());
}
