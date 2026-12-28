//! macOS and iOS: IOSurfaces, which the app's Metal renderer samples in place. The device is one of our own, and Metal keeps no order
//! between two of them, so a picture is handed over only once it is finished.

use gpui::{App, AppContext as _, Bounds, Pixels, Task, Window};
use gpui_platform_apple::surface_pool::SurfacePool;
use objc2_core_foundation::CFRetained;
use objc2_core_video::CVPixelBuffer;
use objc2_metal::{MTLTextureType, MTLTextureUsage};
use wgpu::hal::api::Metal;
use wgpu::hal::{self, Instance as _, metal};
use wgpu::{
    Adapter, Device, DeviceDescriptor, DownlevelFlags, Instance, InstanceFlags, Limits, PollType,
    Queue, SubmissionIndex, TextureUses, TextureView, TextureViewDescriptor,
};

use crate::FORMAT;

/// What to make pictures with.
pub fn device(cx: &App) -> Task<Option<(Device, Queue)>> {
    cx.background_spawn(async {
        let adapter = adapter()?;
        let limits = Limits::downlevel_webgl2_defaults();
        let asked = DeviceDescriptor {
            required_limits: limits.using_resolution(adapter.limits()),
            ..DeviceDescriptor::default()
        };
        adapter.request_device(&asked).await.ok()
    })
}

/// The graphics processor pictures are made on. Nothing is drawn indirectly, so its device is one that can't: as wgpu opens any other
/// it tries indirect command buffers out, and Metal ends the whole process at that where it has none, as in the simulator. Strict,
/// wgpu's Metal half leaves the try out. Its other half is not strict: that turns away what is short of WebGPU, the simulator's among
/// them.
fn adapter() -> Option<Adapter> {
    let desc = hal::InstanceDescriptor {
        name: "ducktape-gpu-canvas",
        flags: InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
        memory_budget_thresholds: Default::default(),
        backend_options: Default::default(),
        telemetry: None,
        display: None,
    };
    // SAFETY: Metal's instance is these flags alone
    let metal = unsafe { metal::Instance::init(&desc) }.ok()?;
    // SAFETY: as above, and no surface is named
    let found = unsafe { metal.enumerate_adapters(None) };
    let mut adapter = found.into_iter().next()?;
    let can = &mut adapter.capabilities.downlevel.flags;
    can.remove(DownlevelFlags::INDIRECT_EXECUTION);
    // SAFETY: it was just made, and nobody else holds it
    let instance = unsafe { Instance::from_hal::<Metal>(metal) };
    // SAFETY: the adapter is that very instance's
    Some(unsafe { instance.create_adapter_from_hal(adapter) })
}

pub struct Canvas {
    pool: SurfacePool,
    size: [u32; 2],
}

/// A finished picture.
#[derive(Clone)]
pub struct Picture(CFRetained<CVPixelBuffer>);

// SAFETY: a pixel buffer is counted by CoreVideo from any thread, and this one is only read once it is made
unsafe impl Send for Picture {}

impl Canvas {
    pub fn new(_: &Device, size: [u32; 2]) -> Option<Self> {
        let pool = SurfacePool::new((size[0] as usize, size[1] as usize))?;
        Some(Self { pool, size })
    }

    /// The renderer keeps nothing of a buffer once its frame is over.
    pub fn pictures(&self) -> Vec<Picture> {
        Vec::new()
    }

    /// Has `draw` paint a picture and submit it, if it does, and waits until it is painted.
    pub fn paint(
        &mut self,
        device: &Device,
        draw: impl FnOnce(&TextureView) -> Option<SubmissionIndex>,
    ) -> Option<Picture> {
        let buffer = self.pool.buffer()?;
        let raw = {
            // SAFETY: Metal's own device is only asked for a texture, and lives as long as `device`
            let metal = unsafe { device.as_hal::<Metal>() }?;
            let usage = MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead;
            self.pool.texture(metal.raw_device(), &buffer, usage)?
        };
        let desc = crate::described(self.size);
        // SAFETY: the texture was made on this device just now, as `desc` says, and holds nothing yet
        let texture = unsafe {
            let size = desc.size.into();
            let raw = metal::Device::texture_from_raw(
                raw,
                FORMAT,
                MTLTextureType::Type2D,
                1,
                1,
                size,
                None,
            );
            let holds = TextureUses::UNINITIALIZED;
            device.create_texture_from_hal::<Metal>(raw, &desc, holds, false)
        };
        let painted = draw(&texture.create_view(&TextureViewDescriptor::default()))?;
        let until = PollType::Wait {
            submission_index: Some(painted),
            timeout: None,
        };
        device.poll(until).ok()?;
        Some(Picture(buffer))
    }
}

impl Picture {
    pub fn lay(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        window.paint_surface(bounds, self.0.clone());
    }

    /// Nobody lays it any more.
    pub fn let_go(self, _: &mut Window) {}
}
