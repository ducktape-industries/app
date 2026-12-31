//! A camera's pictures drawn into gpui: each picture its camera's thread
//! leaves becomes a `RenderImage` (the web page's paint path), fitted into
//! the element's box as an image is (gpui's `ObjectFit`), cut at its edges.
//!
//! Pictures are pulled by drawing: the thread converts a camera frame only
//! while the piece is drawn ([`CameraFeed::wanted`]). A redraw asked for
//! that never came (the window hidden or minimised: gpui draws nothing
//! then) turns the conversion off until the next draw turns it on again.
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gpui_kit::*;

use crate::backend::{self, CameraFeed};
use crate::feed::Lease;

/// One camera, open from [`Camera::new`] until dropped. Emits its
/// [`crate::State`].
pub struct Camera {
    feed: Arc<CameraFeed>,
    lease: Arc<Lease>,
    shown: Option<Arc<RenderImage>>,
    fit: ObjectFit,
    asked: bool,
    told: crate::State,
    _capture: Option<Task<()>>,
    _heard: Task<()>,
}

impl EventEmitter<crate::State> for Camera {}

impl Camera {
    /// Opens `device` (an id [`crate::cameras`] listed; `None`: the
    /// default), its pictures flipped when `mirror` and fitted as `fit`.
    pub fn new(
        device: Option<String>,
        mirror: bool,
        fit: ObjectFit,
        cx: &mut Context<Self>,
    ) -> Self {
        let feed = Arc::new(CameraFeed::default());
        feed.mirror.store(mirror, Ordering::Relaxed);
        feed.wanted.store(true, Ordering::Relaxed);
        let lease = backend::lease_camera(device, feed.clone());
        Self::on(feed, lease, fit, cx)
    }

    /// Opens `device` for what is held close to it: filling the element's box, and drawn nearer
    /// where the system can ([`CameraFeed::near`]).
    #[cfg(all(feature = "scan", not(target_family = "wasm")))]
    pub(crate) fn near(device: Option<String>, cx: &mut Context<Self>) -> Self {
        let feed = Arc::new(CameraFeed::default());
        feed.near.store(true, Ordering::Relaxed);
        feed.wanted.store(true, Ordering::Relaxed);
        let lease = backend::lease_camera(device, feed.clone());
        Self::on(feed, lease, ObjectFit::Cover, cx)
    }

    /// The pictures read beside the ones drawn.
    #[cfg(all(feature = "scan", not(target_family = "wasm")))]
    pub(crate) fn tap(&self) -> crate::feed::Tap {
        self.feed.tap()
    }

    #[cfg(all(
        any(test, feature = "test-support"),
        feature = "scan",
        not(target_family = "wasm")
    ))]
    pub(crate) fn fed(feed: Arc<CameraFeed>, cx: &mut Context<Self>) -> Self {
        let lease = feed.stopping();
        Self::on(feed, lease, ObjectFit::Cover, cx)
    }

    pub fn screen(
        source: crate::Screen,
        fit: ObjectFit,
        sound: bool,
        consent: impl Future<Output = bool> + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let feed = Arc::new(CameraFeed::default());
        feed.wanted.store(true, Ordering::Relaxed);
        feed.sound.wanted.store(sound, Ordering::Relaxed);
        let lease = feed.stopping();
        let capture = source.start(feed.clone(), consent, cx);
        let mut screen = Self::on(feed, lease, fit, cx);
        screen._capture = capture;
        screen
    }

    fn on(
        feed: Arc<CameraFeed>,
        lease: Arc<Lease>,
        fit: ObjectFit,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            if let Some(shown) = this.shown.take() {
                cx.drop_image(shown, None);
            }
        })
        .detach();
        let mut changed = feed.listen_as_piece();
        let _heard = cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |this, cx| this.heard(cx)).is_err() {
                    break;
                }
                if futures_lite::StreamExt::next(&mut changed).await.is_none() {
                    break;
                }
            }
        });
        Self {
            feed,
            lease,
            shown: None,
            fit,
            asked: false,
            told: crate::State::default(),
            _capture: None,
            _heard,
        }
    }

    /// A picture someone else's camera sent, drawn as a camera's is: the
    /// feed is the caller's to fill (its status, its pictures); no device
    /// opens, and nothing is released.
    #[cfg(feature = "call")]
    pub fn remote(fit: ObjectFit, cx: &mut Context<Self>) -> (Self, Arc<CameraFeed>) {
        let feed = Arc::new(CameraFeed::default());
        feed.wanted.store(true, Ordering::Relaxed);
        let camera = Self::on(feed.clone(), feed.stopping(), fit, cx);
        (camera, feed)
    }

    /// The pictures the call's encoder reads beside the ones drawn.
    #[cfg(feature = "call")]
    pub fn feed(&self) -> &Arc<CameraFeed> {
        &self.feed
    }

    /// Flips the pictures from the next one on.
    pub fn set_mirror(&self, mirror: bool) {
        self.feed.mirror.store(mirror, Ordering::Relaxed);
    }

    pub fn set_fit(&mut self, fit: ObjectFit, cx: &mut Context<Self>) {
        if std::mem::discriminant(&self.fit) != std::mem::discriminant(&fit) {
            self.fit = fit;
            cx.notify();
        }
    }

    /// The state as last emitted.
    pub fn state(&self) -> &crate::State {
        &self.told
    }

    /// What lets this camera go at once when dropped ([`crate::Release`]).
    pub fn release(&self) -> crate::Release {
        crate::Release(self.lease.clone())
    }

    /// Whether this camera was let go: its device closes, or never opens.
    #[cfg(feature = "test-support")]
    pub fn let_go(&self) -> bool {
        self.lease.ended()
    }

    fn heard(&mut self, cx: &mut Context<Self>) {
        let (status, device) = self.feed.status();
        let waits = self.feed.picture_waits();
        let state = crate::State {
            status,
            device,
            picture: self.feed.picture_size(),
            ..Default::default()
        };
        if state != self.told {
            self.told = state.clone();
            cx.emit(state);
            cx.notify();
        }
        if waits {
            match self.asked {
                false => {
                    self.asked = true;
                    cx.notify();
                }
                true => self.feed.wanted.store(false, Ordering::Relaxed),
            }
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.lease.end();
    }
}

impl Render for Camera {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.asked = false;
        self.feed.wanted.store(true, Ordering::Relaxed);
        let fresh = self.feed.take_picture();
        if let Some(picture) = fresh
            && let Some(pixels) =
                image::ImageBuffer::from_raw(picture.width, picture.height, picture.bgra)
        {
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
            if let Some(old) = self.shown.replace(image) {
                let _ = window.drop_image(old);
            }
        }
        drawn(self.shown.clone(), &self.fit)
    }
}

pub(crate) fn rendered(picture: crate::backend::Picture) -> Option<Arc<RenderImage>> {
    let pixels = image::ImageBuffer::from_raw(picture.width, picture.height, picture.bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

pub(crate) fn drawn(image: Option<Arc<RenderImage>>, fit: &ObjectFit) -> Canvas<()> {
    let fit = again(fit);
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let Some(image) = image else { return };
            let at = fit.get_bounds(bounds, image.size());
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let _ = window.paint_image(at, at, Corners::default(), image, false);
            });
        },
    )
    .size_full()
}

fn again(fit: &ObjectFit) -> ObjectFit {
    match fit {
        ObjectFit::Fill => ObjectFit::Fill,
        ObjectFit::Contain => ObjectFit::Contain,
        ObjectFit::Cover => ObjectFit::Cover,
        ObjectFit::ScaleDown => ObjectFit::ScaleDown,
        ObjectFit::None => ObjectFit::None,
    }
}

#[cfg(all(test, feature = "call"))]
mod tests {
    use super::Camera;
    use gpui_kit::{ObjectFit, Render as _, TestAppContext};

    #[gpui_kit::test]
    fn a_picture_drawn_before_its_piece_wakes_is_told_with_its_size(cx: &mut TestAppContext) {
        let mut feed = None;
        let (camera, cx) = cx.add_window_view(|_, cx| {
            let (camera, fed) = Camera::remote(ObjectFit::Contain, cx);
            feed = Some(fed);
            camera
        });
        let feed = feed.expect("made with the camera");
        cx.run_until_parked();
        feed.show(crate::backend::Picture {
            width: 2,
            height: 1,
            bgra: vec![0; 8],
        });
        camera.update_in(cx, |camera, window, cx| {
            let _ = camera.render(window, cx);
        });
        assert!(!feed.picture_waits(), "drawn already");
        cx.run_until_parked();
        let told = camera.read_with(cx, |camera, _| camera.state().picture);
        assert_eq!(told, Some([2, 1]));
    }
}
