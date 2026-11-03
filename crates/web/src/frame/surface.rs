//! macOS frames: IOSurface-backed BGRA buffers from one CoreVideo pool per frame size, which gpui
//! samples in place; a buffer the pool hands out again first takes in what it missed.

use std::collections::HashMap;
use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetIOSurface, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferPool, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelBufferPoolMaximumBufferAgeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
    kCVReturnSuccess,
};
use objc2_io_surface::IOSurfaceID;

use super::Rect;
use super::damage::{self, Missing};

pub(crate) type Buffer = CFRetained<CVPixelBuffer>;

/// The buffers of the page's current frame size.
#[derive(Default)]
pub(crate) struct Surfaces {
    pool: Option<Pool>,
}

impl Surfaces {
    pub(crate) fn paint(
        &mut self,
        dirty: &[Rect],
        bytes: &[u8],
        width: i32,
        height: i32,
    ) -> Option<Buffer> {
        let size = (width, height);
        let fits = self.pool.as_ref().is_some_and(|pool| pool.size == size);
        if !fits {
            self.pool = Pool::new(size);
        }
        self.pool.as_mut()?.paint(dirty, bytes)
    }
}

/// One frame size's pool, and what each buffer it made (by its IOSurface) lacks of the newest
/// frame.
struct Pool {
    size: (i32, i32),
    pool: CFRetained<CVPixelBufferPool>,
    missing: HashMap<IOSurfaceID, Missing>,
}

impl Pool {
    fn new(size: (i32, i32)) -> Option<Self> {
        let format = CFNumber::new_i32(kCVPixelFormatType_32BGRA as i32);
        let width = CFNumber::new_i32(size.0);
        let height = CFNumber::new_i32(size.1);
        let surface = CFDictionary::<CFType, CFType>::empty();
        let never = CFNumber::new_f64(0.0);
        // SAFETY: CoreVideo's attribute keys are immutable statics
        let (format_key, width_key, height_key, surface_key, age_key) = unsafe {
            (
                kCVPixelBufferPixelFormatTypeKey,
                kCVPixelBufferWidthKey,
                kCVPixelBufferHeightKey,
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferPoolMaximumBufferAgeKey,
            )
        };
        let values: [&CFType; 4] = [&format, &width, &height, &surface];
        let buffers =
            CFDictionary::from_slices(&[format_key, width_key, height_key, surface_key], &values);
        let ages: [&CFType; 1] = [&never];
        let pool_attributes = CFDictionary::from_slices(&[age_key], &ages);
        let mut pool = ptr::null_mut();
        // SAFETY: both dictionaries map CoreVideo's keys to values of the types it reads, and
        // `pool` outlives the call
        let status = unsafe {
            CVPixelBufferPool::create(
                None,
                Some(pool_attributes.as_opaque()),
                Some(buffers.as_opaque()),
                NonNull::from(&mut pool),
            )
        };
        let pool = NonNull::new(pool).filter(|_| status == kCVReturnSuccess)?;
        // SAFETY: CoreVideo hands the pool over retained
        let pool = unsafe { CFRetained::from_raw(pool) };
        Some(Self {
            size,
            pool,
            missing: HashMap::new(),
        })
    }

    fn paint(&mut self, dirty: &[Rect], bytes: &[u8]) -> Option<Buffer> {
        for missing in self.missing.values_mut() {
            for rect in dirty {
                missing.add(*rect, self.size);
            }
        }
        let mut buffer = ptr::null_mut();
        // SAFETY: `buffer` outlives the call
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, &self.pool, NonNull::from(&mut buffer))
        };
        let buffer = NonNull::new(buffer).filter(|_| status == kCVReturnSuccess)?;
        // SAFETY: CoreVideo hands the buffer over retained
        let buffer = unsafe { CFRetained::from_raw(buffer) };
        let surface = CVPixelBufferGetIOSurface(Some(&buffer))?.id();
        let missed = self.missing.remove(&surface).unwrap_or(Missing::All);
        write(&buffer, &missed.rects(self.size), bytes, self.size)?;
        self.missing.insert(surface, Missing::Rects(Vec::new()));
        Some(buffer)
    }
}

fn write(buffer: &CVPixelBuffer, rects: &[Rect], bytes: &[u8], size: (i32, i32)) -> Option<()> {
    // SAFETY: the buffer is out of the pool and nobody else's yet
    let status = unsafe { CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::empty()) };
    if status != kCVReturnSuccess {
        return None;
    }
    let stride = CVPixelBufferGetBytesPerRow(buffer);
    let base = CVPixelBufferGetBaseAddress(buffer).cast::<u8>();
    let rows = usize::try_from(size.1).unwrap_or_default();
    let mapped = !base.is_null();
    if mapped {
        // SAFETY: a locked buffer's base address holds `stride` bytes for each of its rows
        let to = unsafe { std::slice::from_raw_parts_mut(base, stride * rows) };
        damage::copy(rects, bytes, size.0, to, stride);
    }
    // SAFETY: locked above, with the same flags
    unsafe { CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::empty()) };
    mapped.then_some(())
}
