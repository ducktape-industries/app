//! macOS frames: CEF's IOSurface copied on the GPU, while CEF still holds it, into an
//! IOSurface-backed BGRA buffer of one pool per frame size, which gpui samples in place.

use std::ptr::NonNull;

use gpui_platform_apple::surface_pool::{SurfacePool, surface_texture};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CFRetained;
use objc2_core_video::CVPixelBuffer;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
    MTLBlitCommandEncoder as _, MTLCommandBuffer as _, MTLCommandEncoder as _, MTLCommandQueue,
    MTLCreateSystemDefaultDevice, MTLDevice, MTLOrigin, MTLSize, MTLTexture, MTLTextureUsage,
};

pub(crate) type Buffer = CFRetained<CVPixelBuffer>;

pub(crate) fn copies() -> bool {
    MTLCreateSystemDefaultDevice().is_some()
}

/// The GPU the copies run on and the buffers of the page's current frame size.
#[derive(Default)]
pub(crate) struct Surfaces {
    gpu: Option<Gpu>,
    pool: Option<SurfacePool>,
}

struct Gpu {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
}

impl Surfaces {
    pub(crate) fn copy(&mut self, info: &cef::AcceleratedPaintInfo) -> Option<Buffer> {
        if info.format != cef::ColorType::BGRA_8888 {
            return None;
        }
        let surface = NonNull::new(info.shared_texture_io_surface.cast::<IOSurfaceRef>())?;
        // SAFETY: CEF's IOSurface stays alive until the callback returns, and `surface` is gone
        // before then
        let surface = unsafe { surface.as_ref() };
        let visible = &info.extra.visible_rect;
        let origin = (
            usize::try_from(visible.x).ok()?,
            usize::try_from(visible.y).ok()?,
        );
        let size = (
            usize::try_from(visible.width).ok()?,
            usize::try_from(visible.height).ok()?,
        );
        let inside_width = origin.0 + size.0 <= surface.width();
        let inside_height = origin.1 + size.1 <= surface.height();
        if !(inside_width & inside_height) {
            return None;
        }
        let fits = (self.pool.as_ref()).is_some_and(|pool| pool.size() == size);
        if !fits {
            self.pool = SurfacePool::new(size);
        }
        let pool = self.pool.as_ref()?;
        let buffer = pool.buffer()?;
        if self.gpu.is_none() {
            self.gpu = Gpu::new();
        }
        let gpu = self.gpu.as_ref()?;
        let (whole, read) = (
            (surface.width(), surface.height()),
            MTLTextureUsage::ShaderRead,
        );
        let from = surface_texture(&gpu.device, surface, whole, read)?;
        let to = pool.texture(&gpu.device, &buffer, read)?;
        gpu.blit(&from, origin, size, &to)?;
        Some(buffer)
    }
}

impl Gpu {
    fn new() -> Option<Self> {
        let device = MTLCreateSystemDefaultDevice()?;
        let queue = device.newCommandQueue()?;
        Some(Self { device, queue })
    }

    /// Copies `size` of `from` at `origin` to the top left of `to`, and waits for the GPU to.
    fn blit(
        &self,
        from: &ProtocolObject<dyn MTLTexture>,
        origin: (usize, usize),
        size: (usize, usize),
        to: &ProtocolObject<dyn MTLTexture>,
    ) -> Option<()> {
        let commands = self.queue.commandBuffer()?;
        let encoder = commands.blitCommandEncoder()?;
        // SAFETY: both textures are live and the region lies inside each
        unsafe {
            encoder.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                from,
                0,
                0,
                MTLOrigin { x: origin.0, y: origin.1, z: 0 },
                MTLSize { width: size.0, height: size.1, depth: 1 },
                to,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
            );
        }
        encoder.endEncoding();
        commands.commit();
        commands.waitUntilCompleted();
        Some(())
    }
}
