//! A page's frames, kept where gpui paints them from: CEF's shared textures copied on the GPU into
//! buffers of ours (`frame/surface.rs` on macOS, `frame/dmabuf.rs` on Linux), else one gpui image
//! per paint, where Chromium paints on the CPU or the renderer can't take its textures.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{Bounds, DevicePixels, Pixels, RenderImage, Size, Window};

#[cfg(target_os = "linux")]
mod dmabuf;
#[cfg(target_os = "macos")]
mod surface;

/// One frame of the page, to paint.
#[derive(Clone)]
pub(crate) enum Frame {
    /// A paint Chromium made on the CPU.
    Image(Arc<RenderImage>),
    /// A renderer texture of ours, drawn as this image, of this size.
    #[cfg(target_os = "linux")]
    Texture(Arc<RenderImage>, Size<DevicePixels>),
    /// An IOSurface-backed buffer gpui samples in place.
    #[cfg(target_os = "macos")]
    Surface(surface::Buffer),
}

/// The newest frame CEF painted, not yet shown, and the buffers its shared textures land in.
#[derive(Default)]
pub(crate) struct Frames {
    fresh: RefCell<Option<Frame>>,
    #[cfg(target_os = "macos")]
    surfaces: RefCell<surface::Surfaces>,
    #[cfg(target_os = "linux")]
    dmabufs: RefCell<dmabuf::Dmabufs>,
}

static REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether a page is to hand its frames over as shared textures: the renderer takes them, and
/// none was refused since the app started.
pub(crate) fn accelerated() -> bool {
    let refused = REFUSED.load(Ordering::Relaxed);
    !refused && takes_textures()
}

#[cfg(target_os = "macos")]
fn takes_textures() -> bool {
    surface::copies()
}

#[cfg(target_os = "linux")]
fn takes_textures() -> bool {
    gpui_wgpu::imports_dmabufs()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn takes_textures() -> bool {
    false
}

impl Frames {
    pub(crate) fn painted(&self, bytes: &[u8], width: i32, height: i32) {
        if let Some(image) = image(bytes, width, height) {
            *self.fresh.borrow_mut() = Some(Frame::Image(image));
        }
    }

    pub(crate) fn shared(&self, info: &cef::AcceleratedPaintInfo) -> bool {
        let Some(copied) = self.copy(info) else {
            REFUSED.store(true, Ordering::Relaxed);
            return false;
        };
        *self.fresh.borrow_mut() = Some(copied);
        true
    }

    #[cfg(target_os = "macos")]
    fn copy(&self, info: &cef::AcceleratedPaintInfo) -> Option<Frame> {
        self.surfaces.borrow_mut().copy(info).map(Frame::Surface)
    }

    #[cfg(target_os = "linux")]
    fn copy(&self, info: &cef::AcceleratedPaintInfo) -> Option<Frame> {
        let (image, size) = self.dmabufs.borrow_mut().copy(info)?;
        Some(Frame::Texture(image, size))
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn copy(&self, _: &cef::AcceleratedPaintInfo) -> Option<Frame> {
        None
    }

    pub(crate) fn take(&self) -> Option<Frame> {
        self.fresh.borrow_mut().take()
    }

    pub(crate) fn drop_buffers(&self) {
        #[cfg(target_os = "macos")]
        self.surfaces.take();
        #[cfg(target_os = "linux")]
        self.dmabufs.take();
    }

    pub(crate) fn clear(&self) {
        self.fresh.borrow_mut().take();
        self.drop_buffers();
    }
}

impl Frame {
    pub(crate) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let corners = gpui_kit::Corners::default();
        match self {
            Frame::Image(image) => {
                let _ = window.paint_image(bounds, bounds, corners, image.clone(), 0, false);
            }
            #[cfg(target_os = "linux")]
            Frame::Texture(image, _) => {
                let _ = window.paint_image(bounds, bounds, corners, image.clone(), 0, false);
            }
            #[cfg(target_os = "macos")]
            Frame::Surface(buffer) => window.paint_surface(bounds, buffer.clone()),
        }
    }

    pub(crate) fn size(&self) -> Size<DevicePixels> {
        match self {
            Frame::Image(image) => image.size(0),
            #[cfg(target_os = "linux")]
            Frame::Texture(_, size) => *size,
            #[cfg(target_os = "macos")]
            Frame::Surface(buffer) => surface::size(buffer),
        }
    }

    fn image(&self) -> Option<&Arc<RenderImage>> {
        match self {
            Frame::Image(image) => Some(image),
            #[cfg(target_os = "linux")]
            Frame::Texture(image, _) => Some(image),
            #[cfg(target_os = "macos")]
            Frame::Surface(_) => None,
        }
    }

    /// Lets the atlas drop this frame's tile, unless `next`, shown in its place, draws from it.
    pub(crate) fn release(self, next: Option<&Frame>, window: &mut Window) {
        let Some(image) = self.image() else {
            return;
        };
        let next = next.and_then(Frame::image);
        let kept = next.is_some_and(|next| next.id == image.id);
        if !kept {
            let _ = window.drop_image(image.clone());
        }
    }
}

pub(crate) fn image(bytes: &[u8], width: i32, height: i32) -> Option<Arc<RenderImage>> {
    let width = u32::try_from(width).ok()?;
    let height = u32::try_from(height).ok()?;
    let pixels = image::ImageBuffer::from_raw(width, height, bytes.to_vec())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}
