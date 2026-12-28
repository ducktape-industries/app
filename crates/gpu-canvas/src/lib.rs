//! Pictures made on the graphics processor and laid on a page by the app's own renderer: `device` says what to make them with, a
//! `Canvas` has them painted into textures away from the window's thread, and a `Picture` is one that may be laid.

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use apple::{Canvas, Picture, device};
#[cfg(target_os = "linux")]
pub use linux::{Canvas, Picture, device};

use wgpu::{Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages};

/// What a canvas is painted in, which every renderer of the app samples as it is.
pub const FORMAT: TextureFormat = TextureFormat::Bgra8Unorm;

fn described([width, height]: [u32; 2]) -> TextureDescriptor<'static> {
    TextureDescriptor {
        label: Some("canvas"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}
