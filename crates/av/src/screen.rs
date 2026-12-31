//! A screen share: one choice of source and who asks for it. The system picker yields the
//! stream itself. Where there is none, a display opens only after a yes for this camera.
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gpui_kit::*;

use crate::feed::{CameraFeed, Status};

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) const SCREEN_FPS: u32 = 10;

/// What this device shares and whether the system asks which screen to share.
pub struct Screen {
    picker: bool,
    open: fn(Arc<CameraFeed>),
}

impl Screen {
    pub fn here() -> Self {
        #[cfg(target_os = "linux")]
        if crate::wayland::session() {
            Self {
                picker: true,
                open: |feed| crate::backend::start_screen(feed, crate::wayland::open),
            }
        } else {
            Self {
                picker: false,
                open: |feed| crate::backend::start_screen(feed, crate::x11::open),
            }
        }
        #[cfg(target_os = "macos")]
        if crate::sck::has_picker() {
            Self {
                picker: true,
                open: |feed| crate::backend::start_screen(feed, crate::sck::picked),
            }
        } else {
            Self {
                picker: false,
                open: |feed| crate::backend::start_screen(feed, crate::sck::display),
            }
        }
        #[cfg(target_os = "ios")]
        {
            Self {
                picker: true,
                open: |feed| crate::backend::start_screen(feed, crate::broadcast::open),
            }
        }
        #[cfg(target_family = "wasm")]
        {
            Self {
                picker: true,
                open: crate::web::start_screen,
            }
        }
    }

    #[cfg(feature = "test-support")]
    pub fn test_display() -> Self {
        Self {
            picker: false,
            open: |feed| feed.set_status(Status::Live),
        }
    }

    pub(crate) fn start(
        self,
        feed: Arc<CameraFeed>,
        consent: impl Future<Output = bool> + 'static,
        cx: &mut Context<crate::Camera>,
    ) -> Option<Task<()>> {
        if self.picker {
            (self.open)(feed);
            return None;
        }
        let (end, stopped) = futures_channel::oneshot::channel();
        feed.once_stopped(move || {
            let _ = end.send(());
        });
        Some(cx.spawn(async move |_, _| {
            let stop = async {
                let _ = stopped.await;
                false
            };
            let agreed = futures_lite::future::or(stop, consent).await;
            if feed.stop.load(Ordering::Relaxed) {
                return;
            }
            if agreed {
                (self.open)(feed);
            } else {
                feed.set_status(Status::Gone(ducktape_locale::Phrase::default()));
            }
        }))
    }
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

#[cfg_attr(not(any(target_os = "linux", target_os = "ios")), allow(dead_code))]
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

#[cfg(test)]
mod tests {
    use super::{bgra_of, rows_to_bgra};

    #[cfg(feature = "call")]
    #[gpui_kit::test]
    fn a_picker_is_itself_the_ask_and_cancellation_opens_no_display(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::{Screen, Status};
        let picker = Screen {
            picker: true,
            open: |feed| feed.set_status(Status::Gone(Default::default())),
        };
        let (camera, cx) = cx.add_window_view(|_, cx| {
            crate::Camera::screen(
                picker,
                gpui_kit::ObjectFit::Cover,
                false,
                async { panic!("a second ask") },
                cx,
            )
        });
        cx.run_until_parked();
        let status = camera.read_with(cx, |camera, _| camera.state().status.clone());
        assert!(matches!(status, Status::Gone(_)));
    }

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
}
