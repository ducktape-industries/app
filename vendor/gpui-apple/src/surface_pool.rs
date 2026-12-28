//! ducktape: pixel buffers somebody else draws into on the graphics processor and `paint_surface`
//! samples in place. README.ducktape.md has the whole change.

use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetIOSurface, CVPixelBufferPool, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
    kCVReturnSuccess,
};
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{MTLDevice, MTLPixelFormat, MTLTexture, MTLTextureDescriptor, MTLTextureUsage};

pub type SurfaceTexture = Retained<ProtocolObject<dyn MTLTexture>>;

/// BGRA buffers of one size, each an IOSurface. One is handed out again only once nobody holds it, and the renderer holds what it
/// samples until its GPU work is over, so what is drawn into a buffer never shows on a frame that is on its way.
pub struct SurfacePool {
    size: (usize, usize),
    pool: CFRetained<CVPixelBufferPool>,
}

// SAFETY: CoreVideo's pools may be used from any thread
unsafe impl Send for SurfacePool {}

impl SurfacePool {
    pub fn new(size: (usize, usize)) -> Option<Self> {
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

    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    pub fn buffer(&self) -> Option<CFRetained<CVPixelBuffer>> {
        let mut buffer = ptr::null_mut();
        // SAFETY: `buffer` outlives the call
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, &self.pool, NonNull::from(&mut buffer))
        };
        let buffer = NonNull::new(buffer).filter(|_| status == kCVReturnSuccess)?;
        // SAFETY: CoreVideo hands the buffer over retained
        Some(unsafe { CFRetained::from_raw(buffer) })
    }

    /// One of this pool's buffers as a texture of `device`.
    pub fn texture(
        &self,
        device: &ProtocolObject<dyn MTLDevice>,
        buffer: &CVPixelBuffer,
        usage: MTLTextureUsage,
    ) -> Option<SurfaceTexture> {
        let surface = CVPixelBufferGetIOSurface(Some(buffer))?;
        surface_texture(device, &surface, self.size, usage)
    }
}

/// The top left `size` of a BGRA surface as a texture of `device`.
pub fn surface_texture(
    device: &ProtocolObject<dyn MTLDevice>,
    surface: &IOSurfaceRef,
    (width, height): (usize, usize),
    usage: MTLTextureUsage,
) -> Option<SurfaceTexture> {
    // SAFETY: a 2D BGRA texture no larger than the surface it lies on
    unsafe {
        let descriptor =
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::BGRA8Unorm,
                width,
                height,
                false,
            );
        descriptor.setUsage(usage);
        device.newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
    }
}
