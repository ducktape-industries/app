//! Linux frames: CEF's dmabufs, copied on the GPU, while CEF still holds them, into a texture of
//! gpui's renderer that the page then draws as an image (`gpui_wgpu::copy_dmabuf`).

use std::os::fd::BorrowedFd;
use std::sync::Arc;

use gpui_kit::{DevicePixels, RenderImage, Size};
use gpui_wgpu::{Dmabuf, DmabufFormat, DmabufImage, DmabufPlane, DmabufRect};

/// The texture the page's frames land in.
#[derive(Default)]
pub(crate) struct Dmabufs {
    image: Option<DmabufImage>,
}

impl Dmabufs {
    pub(crate) fn copy(
        &mut self,
        info: &cef::AcceleratedPaintInfo,
    ) -> Option<(Arc<RenderImage>, Size<DevicePixels>)> {
        let format = match info.format {
            cef::ColorType::BGRA_8888 => DmabufFormat::Bgra8,
            cef::ColorType::RGBA_8888 => DmabufFormat::Rgba8,
            _ => return None,
        };
        let count = usize::try_from(info.plane_count)
            .ok()?
            .min(info.planes.len());
        let mut planes = Vec::with_capacity(count);
        for plane in &info.planes[..count] {
            if plane.fd < 0 {
                return None;
            }
            // SAFETY: CEF keeps the plane's fd open until the callback returns, and `planes` is
            // gone before then
            let fd = unsafe { BorrowedFd::borrow_raw(plane.fd) };
            planes.push(DmabufPlane {
                fd,
                offset: plane.offset,
                stride: plane.stride,
            });
        }
        let coded = &info.extra.coded_size;
        let visible = &info.extra.visible_rect;
        let frame = Dmabuf {
            width: u32::try_from(coded.width).ok()?,
            height: u32::try_from(coded.height).ok()?,
            visible: DmabufRect {
                x: u32::try_from(visible.x).ok()?,
                y: u32::try_from(visible.y).ok()?,
                width: u32::try_from(visible.width).ok()?,
                height: u32::try_from(visible.height).ok()?,
            },
            format,
            modifier: info.modifier,
            planes: &planes,
        };
        let copied = gpui_wgpu::copy_dmabuf(&frame, &mut self.image, placeholder);
        if let Err(error) = copied {
            log::warn!("a web frame was not copied: {error:#}");
            return None;
        }
        let image = self.image.as_ref()?.image().clone();
        let size = gpui_kit::size(DevicePixels(visible.width), DevicePixels(visible.height));
        Some((image, size))
    }
}

fn placeholder() -> Arc<RenderImage> {
    let pixel = image::RgbaImage::new(1, 1);
    Arc::new(RenderImage::new(vec![image::Frame::new(pixel)]))
}
