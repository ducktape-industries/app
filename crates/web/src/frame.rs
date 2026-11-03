//! A page's frames as CEF paints them, kept where gpui paints them from: on macOS IOSurfaces gpui
//! samples in place, each paint copying in only what its buffer lacks (`frame/surface.rs`);
//! elsewhere one gpui image per paint.

use std::cell::RefCell;
use std::sync::Arc;

use gpui_kit::{Bounds, DevicePixels, Pixels, RenderImage, Size, Window};

#[cfg(any(target_os = "macos", test))]
mod damage;
#[cfg(target_os = "macos")]
mod surface;

/// A rect of a frame in view pixels: x, y, width, height.
#[cfg(any(target_os = "macos", test))]
pub(crate) type Rect = (i32, i32, i32, i32);

#[cfg(target_os = "macos")]
type Held = surface::Buffer;
#[cfg(not(target_os = "macos"))]
type Held = Arc<RenderImage>;

/// One frame of the page, to paint.
#[derive(Clone)]
pub(crate) struct Frame(Held);

/// The newest frame CEF painted, not yet shown, and the buffers the next ones land in.
#[derive(Default)]
pub(crate) struct Frames {
    fresh: RefCell<Option<Frame>>,
    #[cfg(target_os = "macos")]
    surfaces: RefCell<surface::Surfaces>,
}

impl Frames {
    pub(crate) fn painted(&self, dirty: &[cef::Rect], bytes: &[u8], width: i32, height: i32) {
        let painted = self.paint(dirty, bytes, width, height);
        if painted.is_some() {
            *self.fresh.borrow_mut() = painted;
        }
    }

    #[cfg(target_os = "macos")]
    fn paint(&self, dirty: &[cef::Rect], bytes: &[u8], width: i32, height: i32) -> Option<Frame> {
        let dirty: Vec<Rect> = dirty
            .iter()
            .map(|rect| (rect.x, rect.y, rect.width, rect.height))
            .collect();
        let buffer = self
            .surfaces
            .borrow_mut()
            .paint(&dirty, bytes, width, height);
        buffer.map(Frame)
    }

    #[cfg(not(target_os = "macos"))]
    fn paint(&self, _: &[cef::Rect], bytes: &[u8], width: i32, height: i32) -> Option<Frame> {
        image(bytes, width, height).map(Frame)
    }

    pub(crate) fn take(&self) -> Option<Frame> {
        self.fresh.borrow_mut().take()
    }

    pub(crate) fn drop_buffers(&self) {
        #[cfg(target_os = "macos")]
        self.surfaces.take();
    }

    pub(crate) fn clear(&self) {
        self.fresh.borrow_mut().take();
        self.drop_buffers();
    }
}

impl Frame {
    #[cfg(target_os = "macos")]
    pub(crate) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        window.paint_surface(bounds, self.0.clone());
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let corners = gpui_kit::Corners::default();
        let _ = window.paint_image(bounds, bounds, corners, self.0.clone(), 0, false);
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn size(&self) -> Size<DevicePixels> {
        let width = objc2_core_video::CVPixelBufferGetWidth(&self.0);
        let height = objc2_core_video::CVPixelBufferGetHeight(&self.0);
        gpui_kit::size(DevicePixels(width as i32), DevicePixels(height as i32))
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn size(&self) -> Size<DevicePixels> {
        self.0.size(0)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn release(self, _: &mut Window) {}

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn release(self, window: &mut Window) {
        let _ = window.drop_image(self.0);
    }
}

pub(crate) fn image(bytes: &[u8], width: i32, height: i32) -> Option<Arc<RenderImage>> {
    let width = u32::try_from(width).ok()?;
    let height = u32::try_from(height).ok()?;
    let pixels = image::ImageBuffer::from_raw(width, height, bytes.to_vec())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}
