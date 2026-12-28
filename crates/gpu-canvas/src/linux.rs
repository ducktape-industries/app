//! Linux: textures of the renderer's own device. What is submitted there before a frame is in that frame, so nobody waits for it.

use std::sync::Arc;

use gpui::{App, Bounds, Corners, Pixels, RenderImage, Task, Window};
use gpui_wgpu::{TextureImage, drawing_device};
use wgpu::{Device, Queue, SubmissionIndex, TextureView, TextureViewDescriptor};

/// What to make pictures with: the device of this thread's windows, none before one is drawn on.
pub fn device(_: &App) -> Task<Option<(Device, Queue)>> {
    let drawn_on = drawing_device();
    Task::ready(drawn_on.map(|(device, queue)| ((*device).clone(), (*queue).clone())))
}

/// Two in turn, so that a new picture is another image and is seen to be one.
pub struct Canvas {
    images: [Arc<TextureImage>; 2],
    next: usize,
}

/// A finished picture, whose texture stays for as long as anyone may lay it.
#[derive(Clone)]
pub struct Picture(Arc<TextureImage>);

fn placeholder() -> Arc<RenderImage> {
    let pixel = image::RgbaImage::new(1, 1);
    Arc::new(RenderImage::new(vec![image::Frame::new(pixel)]))
}

impl Canvas {
    pub fn new(device: &Device, size: [u32; 2]) -> Option<Self> {
        let images = [(); 2].map(|()| {
            let texture = device.create_texture(&crate::described(size));
            Arc::new(TextureImage::new(device.clone(), texture, placeholder()))
        });
        Some(Self { images, next: 0 })
    }

    /// What the renderer's atlas keeps of this until each is let go of.
    pub fn pictures(&self) -> Vec<Picture> {
        self.images.iter().cloned().map(Picture).collect()
    }

    /// Has `draw` paint a picture and submit it, if it does.
    pub fn paint(
        &mut self,
        _: &Device,
        draw: impl FnOnce(&TextureView) -> Option<SubmissionIndex>,
    ) -> Option<Picture> {
        let image = &self.images[self.next];
        let view = TextureViewDescriptor::default();
        draw(&image.texture().create_view(&view))?;
        self.next = 1 - self.next;
        Some(Picture(image.clone()))
    }
}

impl Picture {
    /// One the renderer cannot take is left out.
    pub fn lay(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let image = self.0.image().clone();
        let _ = window.paint_image(bounds, bounds, Corners::default(), image, false);
    }

    /// Nobody lays it any more.
    pub fn let_go(self, window: &mut Window) {
        let _ = window.drop_image(self.0.image().clone());
    }
}
