//! A picture that moves, as it plays. It holds the frame it shows and the one after it, which is
//! decoded off the UI thread while the one before it shows, so how long it runs costs no memory.

use crate::{
    AnyWindowHandle, AppContext as _, AsyncApp, AtlasTile, ImageId, PlatformAtlas, RenderImage,
    RenderImageParams, Result,
};
use collections::FxHashMap;
use image::Frame;
use smallvec::SmallVec;
use std::{
    cell::RefCell,
    mem,
    sync::{Arc, Weak},
    time::Duration,
};

/// The frames a picture has yet to show, each decoded as it is asked for.
pub(crate) type Upcoming = Box<dyn Iterator<Item = Frame> + Send>;

/// The frame after the one a picture shows.
enum Next {
    /// Nobody asked for it yet.
    Undecoded(Upcoming),
    /// On its way from the background.
    Decoding,
    /// Shown as soon as the one before it has stood its time.
    Decoded(Frame, Upcoming),
    /// There is none: the frame it shows stands for good.
    Never,
}

/// The frame a picture shows, when it is over, and who plays it.
pub(crate) struct Reel {
    shown: Frame,
    shown_before: usize,
    stands_until: Duration,
    next: Next,
    awaiting: SmallVec<[AnyWindowHandle; 1]>,
    playing: Weak<()>,
}

impl Reel {
    pub(crate) fn new(shown: Frame, next: Frame, rest: Upcoming) -> Self {
        Self {
            shown,
            shown_before: 0,
            stands_until: Duration::ZERO,
            next: Next::Decoded(next, rest),
            awaiting: SmallVec::new(),
            playing: Weak::new(),
        }
    }

    pub(crate) fn shown(&self) -> (usize, &Frame) {
        (self.shown_before, &self.shown)
    }

    pub(crate) fn into_shown(self) -> Frame {
        self.shown
    }

    pub(crate) fn play(&mut self, clock: Duration) -> Arc<()> {
        if let Some(playing) = self.playing.upgrade() {
            return playing;
        }
        let playing = Arc::new(());
        self.playing = Arc::downgrade(&playing);
        self.stands_until = clock + Duration::from(self.shown.delay());
        playing
    }

    fn go_to(&mut self, clock: Duration, window: AnyWindowHandle) -> Option<Duration> {
        let is_due = clock >= self.stands_until;
        self.next = match mem::replace(&mut self.next, Next::Never) {
            Next::Decoded(frame, rest) if is_due => {
                let lasts = Duration::from(frame.delay());
                let on_pace = self.stands_until + lasts;
                self.stands_until = match on_pace > clock {
                    true => on_pace,
                    false => clock + lasts,
                };
                self.shown = frame;
                self.shown_before += 1;
                Next::Undecoded(rest)
            }
            next => next,
        };
        if matches!(self.next, Next::Never) {
            return None;
        }
        let rests = self.stands_until.saturating_sub(clock);
        if !rests.is_zero() {
            return Some(rests);
        }
        if !self.awaiting.contains(&window) {
            self.awaiting.push(window);
        }
        None
    }

    fn starts_decoding(&mut self) -> Option<Upcoming> {
        match mem::replace(&mut self.next, Next::Decoding) {
            Next::Undecoded(rest) => Some(rest),
            next => {
                self.next = next;
                None
            }
        }
    }

    fn decoded(&mut self, next: Option<Frame>, rest: Upcoming) -> SmallVec<[AnyWindowHandle; 1]> {
        self.next = match next {
            Some(frame) => Next::Decoded(frame, rest),
            None => Next::Never,
        };
        mem::take(&mut self.awaiting)
    }
}

pub(crate) fn go_to(
    image: &Arc<RenderImage>,
    clock: Duration,
    window: AnyWindowHandle,
    cx: &AsyncApp,
) -> Option<Duration> {
    let mut reel = image.reel()?.lock();
    let rests = reel.go_to(clock, window);
    if let Some(mut rest) = reel.starts_decoding() {
        let decoding = cx
            .background_executor()
            .spawn(async move { (rest.next(), rest) });
        let image = Arc::downgrade(image);
        cx.spawn(async move |cx| {
            let (next, rest) = decoding.await;
            let awaiting = image
                .upgrade()
                .and_then(|image| Some(image.reel()?.lock().decoded(next, rest)));
            for window in awaiting.into_iter().flatten() {
                cx.update_window(window, |_, window, _| window.step_motion())
                    .ok();
            }
        })
        .detach();
    }
    rests
}

const SHOWN_AND_THE_ONE_BEFORE: usize = 2;

/// The frames of moving pictures in a window's atlas: the last one drawn and the one before it.
pub(crate) struct MovingTiles {
    atlas: Arc<dyn PlatformAtlas>,
    held: RefCell<FxHashMap<ImageId, SmallVec<[usize; SHOWN_AND_THE_ONE_BEFORE + 1]>>>,
}

impl MovingTiles {
    pub(crate) fn new(atlas: Arc<dyn PlatformAtlas>) -> Self {
        Self {
            atlas,
            held: RefCell::default(),
        }
    }

    pub(crate) fn tile(&self, image: &RenderImage) -> Result<Option<AtlasTile>> {
        let Some((frame_index, tile)) = image.tile(&*self.atlas)? else {
            return Ok(None);
        };
        let mut held = self.held.borrow_mut();
        let held = held.entry(image.id).or_default();
        if held.last() != Some(&frame_index) {
            held.push(frame_index);
        }
        if held.len() > SHOWN_AND_THE_ONE_BEFORE {
            let gone = held.remove(0);
            self.remove(image.id, gone);
        }
        Ok(Some(tile))
    }

    pub(crate) fn drop_image(&self, image_id: ImageId) {
        let held = self.held.borrow_mut().remove(&image_id);
        for frame_index in held.into_iter().flatten() {
            self.remove(image_id, frame_index);
        }
    }

    fn remove(&self, image_id: ImageId, frame_index: usize) {
        let params = RenderImageParams {
            image_id,
            frame_index,
        };
        self.atlas.remove(&params.into());
    }
}
