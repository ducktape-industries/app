//! The scanner: the camera that looks away from the person, and what the QR code in its pictures says. A picture is
//! read aside while the camera goes on, and the next one read is the newest there is by then. It is the one reader of
//! codes every shell uses; what a code's text means is the shell's.
use futures_lite::StreamExt as _;
use gpui_kit::*;

use crate::{Camera, CameraDevice, Facing, State};

/// What a code in a picture says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scanned(pub String);

#[derive(Default)]
pub struct Scanner {
    camera: Option<Entity<Camera>>,
    _opening: Option<Task<()>>,
    _reading: Option<Task<()>>,
    _heard: Option<Subscription>,
}

impl EventEmitter<Scanned> for Scanner {}

impl Scanner {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let opening = cx.spawn(async move |this, cx| {
            let listed = cx.background_spawn(async { crate::cameras().unwrap_or_default() });
            let device = away(listed.await);
            this.update(cx, |this, cx| {
                let camera = cx.new(|cx| Camera::near(device, cx));
                this.read(camera, cx);
            })
            .ok();
        });
        Self {
            _opening: Some(opening),
            ..Self::default()
        }
    }

    /// One whose camera is where `status` says.
    #[cfg(feature = "test-support")]
    pub fn at_for_test(status: crate::Status, cx: &mut Context<Self>) -> Self {
        let feed = std::sync::Arc::new(crate::backend::CameraFeed::default());
        feed.set_status(status);
        let camera = cx.new(|cx| Camera::fed(feed, cx));
        let mut scanner = Self::default();
        scanner.read(camera, cx);
        scanner
    }

    /// The camera whose pictures are read, to draw; none until the cameras are listed.
    pub fn camera(&self) -> Option<&Entity<Camera>> {
        self.camera.as_ref()
    }

    pub fn state(&self, cx: &App) -> State {
        let camera = self.camera.as_ref();
        camera.map_or_else(State::default, |camera| camera.read(cx).state().clone())
    }

    fn read(&mut self, camera: Entity<Camera>, cx: &mut Context<Self>) {
        let mut pictures = camera.read(cx).tap();
        self._reading = Some(cx.spawn(async move |this, cx| {
            while pictures.next().await.is_some() {
                let Some(picture) = pictures.take_picture() else {
                    continue;
                };
                let said = cx.background_spawn(async move { said_in(&picture) }).await;
                let Some(said) = said else {
                    continue;
                };
                if this.update(cx, |_, cx| cx.emit(Scanned(said))).is_err() {
                    return;
                }
            }
        }));
        self._heard = Some(cx.subscribe(&camera, |_, _, _: &State, cx| cx.notify()));
        self.camera = Some(camera);
        cx.notify();
    }
}

fn away(listed: Vec<CameraDevice>) -> Option<String> {
    let mut listed = listed.into_iter();
    let back = listed.find(|camera| camera.facing == Facing::Back)?;
    Some(back.device.id)
}

fn said_in(picture: &crate::backend::Picture) -> Option<String> {
    let grey = |pixel: &[u8]| {
        let [blue, green, red] = [pixel[0], pixel[1], pixel[2]].map(u32::from);
        ((blue * 29 + green * 150 + red * 77) >> 8) as u8
    };
    let grey = picture.bgra.chunks_exact(4).map(grey).collect();
    let code = rxing::BarcodeFormat::QR_CODE;
    let read = rxing::helpers::detect_in_luma(grey, picture.width, picture.height, Some(code));
    read.ok().map(|read| read.getText().to_owned())
}

#[cfg(test)]
mod tests;
