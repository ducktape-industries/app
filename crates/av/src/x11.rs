//! Linux: the X display's root window, read whole a few times a second as a shared screen's
//! pictures. A Wayland session's screen is the compositor's to give: none is read there.
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, Window};
use x11rb::rust_connection::RustConnection;

use crate::backend::{Got, Source, Status};
use crate::screen::{SCREEN_FPS, bgra_of};

pub(crate) struct Screen {
    connection: RustConnection,
    root: Window,
    width: u16,
    height: u16,
    every: Duration,
    next: Instant,
}

pub(crate) fn open(_: &std::sync::Arc<crate::feed::CameraFeed>) -> Result<Screen, Status> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if wayland {
        return Err(Status::NoDevice);
    }
    let (connection, number) = x11rb::connect(None).map_err(|_| Status::NoDevice)?;
    let screen = connection
        .setup()
        .roots
        .get(number)
        .ok_or(Status::NoDevice)?;
    let (root, width, height) = (screen.root, screen.width_in_pixels, screen.height_in_pixels);
    Ok(Screen {
        connection,
        root,
        width,
        height,
        every: Duration::from_millis(1000 / u64::from(SCREEN_FPS)),
        next: Instant::now(),
    })
}

impl Source for Screen {
    fn next(&mut self, wait: Duration, wanted: bool, _: bool) -> Result<Got, Status> {
        let now = Instant::now();
        if self.next > now {
            std::thread::sleep((self.next - now).min(wait));
            return Ok(Got::Frame);
        }
        self.next = now + self.every;
        if !wanted {
            return Ok(Got::Frame);
        }
        let (width, height) = (self.width, self.height);
        let image = self
            .connection
            .get_image(ImageFormat::Z_PIXMAP, self.root, 0, 0, width, height, !0)
            .map_err(|error| Status::Failed(error.to_string()))?
            .reply()
            .map_err(|error| Status::Gone(error.to_string()))?;
        let picture = bgra_of(u32::from(width), u32::from(height), &image.data);
        Ok(picture.map_or(Got::Frame, Got::Picture))
    }
}
