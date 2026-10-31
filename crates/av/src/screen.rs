//! A shared screen as a camera's pictures: the main display, captured by ScreenCaptureKit on
//! macOS, read off the X display on Linux, or picked in the browser, left in a camera feed for
//! the piece that draws it and a call's encoder.
use std::sync::Arc;

use gpui_kit::*;

use crate::feed::CameraFeed;
#[cfg(any(target_os = "ios", target_os = "android"))]
use crate::feed::Status;

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) const SCREEN_FPS: u32 = 10;

#[cfg(any(target_os = "ios", target_os = "android"))]
fn set(feed: &CameraFeed, status: Status) {
    feed.status.lock().expect("feed status").0 = status;
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn start(feed: Arc<CameraFeed>, _: &mut Context<crate::Camera>) -> Option<Task<()>> {
    crate::backend::start_screen(feed);
    None
}

#[cfg(target_family = "wasm")]
pub(crate) fn start(feed: Arc<CameraFeed>, _: &mut Context<crate::Camera>) -> Option<Task<()>> {
    crate::web::start_screen(feed);
    None
}

#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) fn start(feed: Arc<CameraFeed>, _: &mut Context<crate::Camera>) -> Option<Task<()>> {
    set(&feed, Status::NoDevice);
    None
}

/// `width` by `height` pixels of blue, green, red and one unused byte each, as a picture.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn bgra_of(width: u32, height: u32, bgrx: &[u8]) -> Option<crate::feed::Picture> {
    let pixels = width as usize * height as usize;
    let short = bgrx.len() < pixels * 4;
    if pixels == 0 || short {
        return None;
    }
    let mut bgra = bgrx[..pixels * 4].to_vec();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    Some(crate::feed::Picture {
        width,
        height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::bgra_of;

    #[test]
    fn a_pixel_keeps_its_colour_and_is_opaque() {
        let picture = bgra_of(1, 1, &[1, 2, 3, 0]).unwrap();
        assert_eq!(picture.bgra, [1, 2, 3, 255]);
    }

    #[test]
    fn a_frame_short_of_its_size_is_no_picture() {
        assert_eq!(bgra_of(2, 1, &[0; 4]), None);
        assert_eq!(bgra_of(0, 1, &[]), None);
    }
}
