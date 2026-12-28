// ducktape: textures on this renderer's own device that somebody else draws into, handed out as an
// image's atlas tile (`WgpuAtlas`), so they draw with no upload. README.ducktape.md has the whole
// change.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::{Arc, LazyLock};

use gpui::{ImageId, RenderImage};
use parking_lot::Mutex;

use crate::{GpuContext, WgpuContext};

thread_local! {
    static CONTEXT: RefCell<Weak<RefCell<Option<WgpuContext>>>> = RefCell::default();
}

/// Each image's texture, and the device it is of.
static IMAGES: LazyLock<Mutex<HashMap<ImageId, (wgpu::Device, wgpu::Texture)>>> =
    LazyLock::new(Default::default);

/// A texture of this renderer's device that `image` draws from wherever it is painted. What is drawn
/// into it on the device's queue before a frame is on the screen with that frame.
pub struct TextureImage {
    image: Arc<RenderImage>,
    texture: wgpu::Texture,
    device: wgpu::Device,
}

impl TextureImage {
    /// `texture` is of `device`, which `drawing_device` gives, and can be sampled; `placeholder` is an
    /// image of its own, whose pixels are never read.
    pub fn new(
        device: wgpu::Device,
        texture: wgpu::Texture,
        placeholder: Arc<RenderImage>,
    ) -> Self {
        let kept = (device.clone(), texture.clone());
        IMAGES.lock().insert(placeholder.id, kept);
        Self {
            image: placeholder,
            texture,
            device,
        }
    }

    pub fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    pub(crate) fn fits(
        &self,
        context: &WgpuContext,
        size: wgpu::Extent3d,
        format: wgpu::TextureFormat,
    ) -> bool {
        let same_device = self.device == *context.device;
        let same_size = self.texture.size() == size;
        let same_format = self.texture.format() == format;
        same_device & same_size & same_format
    }
}

impl Drop for TextureImage {
    fn drop(&mut self) {
        IMAGES.lock().remove(&self.image.id);
    }
}

pub(crate) fn remember(context: &GpuContext) {
    CONTEXT.with_borrow_mut(|remembered| *remembered = Rc::downgrade(context));
}

/// The texture `image` draws from, unless it is of a device that was lost since.
pub(crate) fn texture(image: ImageId, device: &wgpu::Device) -> Option<wgpu::Texture> {
    let images = IMAGES.lock();
    let (own, texture) = images.get(&image)?;
    (own == device).then(|| texture.clone())
}

pub(crate) fn context() -> Option<WgpuContext> {
    let shared = CONTEXT.with_borrow(Weak::upgrade)?;
    let context = shared.borrow().clone();
    context
}

/// The device this thread's windows are drawn on and its queue, once there is one and unless it is lost.
pub fn drawing_device() -> Option<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
    let context = context().filter(|context| !context.device_lost())?;
    Some((context.device, context.queue))
}
