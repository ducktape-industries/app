//! macOS frames: CEF's IOSurface copied on the GPU, while CEF still holds it, into an
//! IOSurface-backed BGRA buffer from one CoreVideo pool per frame size, which gpui samples in place.

use std::ptr::{self, NonNull};

use gpui_kit::{DevicePixels, Size};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetIOSurface, CVPixelBufferGetWidth,
    CVPixelBufferPool, kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
    MTLBlitCommandEncoder as _, MTLCommandBuffer as _, MTLCommandEncoder as _, MTLCommandQueue,
    MTLCreateSystemDefaultDevice, MTLDevice, MTLOrigin, MTLPixelFormat, MTLSize, MTLTexture,
    MTLTextureDescriptor, MTLTextureUsage,
};

pub(crate) type Buffer = CFRetained<CVPixelBuffer>;

pub(crate) fn copies() -> bool {
    MTLCreateSystemDefaultDevice().is_some()
}

pub(crate) fn size(buffer: &Buffer) -> Size<DevicePixels> {
    let width = CVPixelBufferGetWidth(buffer) as i32;
    let height = CVPixelBufferGetHeight(buffer) as i32;
    gpui_kit::size(DevicePixels(width), DevicePixels(height))
}

/// The GPU the copies run on and the buffers of the page's current frame size.
#[derive(Default)]
pub(crate) struct Surfaces {
    gpu: Option<Gpu>,
    pool: Option<Pool>,
}

struct Gpu {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
}

/// One frame size's pool.
struct Pool {
    size: (usize, usize),
    pool: CFRetained<CVPixelBufferPool>,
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
        let fits = self.pool.as_ref().is_some_and(|pool| pool.size == size);
        if !fits {
            self.pool = Pool::new(size);
        }
        let buffer = self.pool.as_ref()?.buffer()?;
        let target = CVPixelBufferGetIOSurface(Some(&buffer))?;
        if self.gpu.is_none() {
            self.gpu = Gpu::new();
        }
        let gpu = self.gpu.as_ref()?;
        let from = gpu.texture(surface, surface.width(), surface.height())?;
        let to = gpu.texture(&target, size.0, size.1)?;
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

    fn texture(
        &self,
        surface: &IOSurfaceRef,
        width: usize,
        height: usize,
    ) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
        // SAFETY: a 2D BGRA texture of the surface's own size, read and written by blits only
        unsafe {
            let descriptor =
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::BGRA8Unorm,
                    width,
                    height,
                    false,
                );
            descriptor.setUsage(MTLTextureUsage::ShaderRead);
            self.device
                .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
        }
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

impl Pool {
    fn new(size: (usize, usize)) -> Option<Self> {
        let format = CFNumber::new_i32(kCVPixelFormatType_32BGRA as i32);
        let width = CFNumber::new_i32(i32::try_from(size.0).ok()?);
        let height = CFNumber::new_i32(i32::try_from(size.1).ok()?);
        let surface = CFDictionary::<CFType, CFType>::empty();
        let metal = CFNumber::new_i32(1);
        // SAFETY: CoreVideo's attribute keys are immutable statics
        let keys = unsafe {
            [
                kCVPixelBufferPixelFormatTypeKey,
                kCVPixelBufferWidthKey,
                kCVPixelBufferHeightKey,
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            ]
        };
        let values: [&CFType; 5] = [&format, &width, &height, &surface, &metal];
        let buffers = CFDictionary::from_slices(&keys, &values);
        let mut pool = ptr::null_mut();
        // SAFETY: the dictionary maps CoreVideo's keys to values of the types it reads, and
        // `pool` outlives the call
        let status = unsafe {
            CVPixelBufferPool::create(
                None,
                None,
                Some(buffers.as_opaque()),
                NonNull::from(&mut pool),
            )
        };
        let pool = NonNull::new(pool).filter(|_| status == kCVReturnSuccess)?;
        // SAFETY: CoreVideo hands the pool over retained
        let pool = unsafe { CFRetained::from_raw(pool) };
        Some(Self { size, pool })
    }

    fn buffer(&self) -> Option<Buffer> {
        let mut buffer = ptr::null_mut();
        // SAFETY: `buffer` outlives the call
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, &self.pool, NonNull::from(&mut buffer))
        };
        let buffer = NonNull::new(buffer).filter(|_| status == kCVReturnSuccess)?;
        // SAFETY: CoreVideo hands the buffer over retained
        Some(unsafe { CFRetained::from_raw(buffer) })
    }
}
