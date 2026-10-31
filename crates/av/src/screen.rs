//! A shared screen as a camera's pictures: the main display, captured by ScreenCaptureKit on
//! macOS, read off the X display or picked in the ScreenCast portal on Linux, mirrored by
//! MediaProjection on Android, broadcast by ReplayKit's extension on iOS, or picked in
//! the browser, left in a camera feed for the piece that draws it and a call's encoder.
use std::sync::Arc;

use gpui_kit::*;

use crate::feed::CameraFeed;

#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", target_os = "android")),
    allow(dead_code)
)]
pub(crate) const SCREEN_FPS: u32 = 10;

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    target_os = "ios"
))]
pub(crate) fn start(feed: Arc<CameraFeed>, _: &mut Context<crate::Camera>) -> Option<Task<()>> {
    crate::backend::start_screen(feed);
    None
}

#[cfg(target_family = "wasm")]
pub(crate) fn start(feed: Arc<CameraFeed>, _: &mut Context<crate::Camera>) -> Option<Task<()>> {
    crate::web::start_screen(feed);
    None
}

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

#[cfg_attr(
    not(any(target_os = "linux", target_os = "android", target_os = "ios")),
    allow(dead_code)
)]
pub(crate) fn rows_to_bgra(
    pixels: &[u8],
    row: usize,
    width: u32,
    height: u32,
    red_first: bool,
) -> Option<crate::feed::Picture> {
    let (across, down) = (width as usize, height as usize);
    let line = across * 4;
    if across == 0 || down == 0 || row < line || pixels.len() < row * (down - 1) + line {
        return None;
    }
    let (blue, red) = if red_first { (2, 0) } else { (0, 2) };
    let mut bgra = Vec::with_capacity(line * down);
    for rows in pixels.chunks(row).take(down) {
        for pixel in rows[..line].chunks_exact(4) {
            bgra.extend_from_slice(&[pixel[blue], pixel[1], pixel[red], 255]);
        }
    }
    Some(crate::feed::Picture {
        width,
        height,
        bgra,
    })
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn points(width: i32, height: i32, dpi: i32, point_dpi: i32) -> Option<(i32, i32)> {
    if width <= 0 || height <= 0 || dpi <= 0 {
        return None;
    }
    let scale = |pixels: i32| (i64::from(pixels) * i64::from(point_dpi) / i64::from(dpi)) as i32;
    let even = |side: i32| (side & !1).max(2);
    Some((even(scale(width)), even(scale(height))))
}

#[cfg(test)]
mod tests {
    use super::{bgra_of, points, rows_to_bgra};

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

    #[test]
    fn rgba_rows_lose_their_padding_and_swap_red_and_blue() {
        let rows = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0];
        let picture = rows_to_bgra(&rows, 8, 1, 2, true).unwrap();
        assert_eq!(picture.bgra, [3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn bgrx_rows_lose_their_padding_and_keep_their_order() {
        let rows = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0];
        let picture = rows_to_bgra(&rows, 8, 1, 2, false).unwrap();
        assert_eq!(picture.bgra, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn rgba_rows_short_of_the_picture_are_none() {
        assert_eq!(rows_to_bgra(&[0; 11], 8, 1, 2, true), None);
        assert_eq!(rows_to_bgra(&[0; 16], 4, 2, 2, true), None);
        assert_eq!(rows_to_bgra(&[], 4, 0, 1, true), None);
    }

    #[test]
    fn a_display_in_points_is_even_and_never_empty() {
        assert_eq!(points(1080, 2400, 420, 160), Some((410, 914)));
        assert_eq!(points(1, 1, 640, 160), Some((2, 2)));
        assert_eq!(points(1080, 2400, 0, 160), None);
    }
}
