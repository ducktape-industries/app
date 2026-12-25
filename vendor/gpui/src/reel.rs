//! A picture that moves, as it plays. It holds the frame it shows and the one after it, which is
//! decoded off the UI thread while the one before it shows, so how long it runs costs no memory.

use crate::{AnyWindowHandle, App, AppContext as _, EntityId, RenderImage};
use image::Frame;
use smallvec::SmallVec;
use std::{mem, sync::Arc, time::Duration};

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

/// A view a picture is painted by.
pub(crate) type ShownBy = (AnyWindowHandle, EntityId);

/// The frame a picture shows, when it is over, and which views wait for the one after it.
pub(crate) struct Reel {
    shown: Frame,
    shown_before: usize,
    /// Told once it is played.
    stands_until: Option<Duration>,
    next: Next,
    awaiting: SmallVec<[ShownBy; 1]>,
}

impl Reel {
    pub(crate) fn new(shown: Frame, next: Frame, rest: Upcoming) -> Self {
        Self {
            shown,
            shown_before: 0,
            stands_until: None,
            next: Next::Decoded(next, rest),
            awaiting: SmallVec::new(),
        }
    }

    pub(crate) fn shown(&self) -> (usize, &Frame) {
        (self.shown_before, &self.shown)
    }

    pub(crate) fn into_shown(self) -> Frame {
        self.shown
    }

    /// Shows the frame after this one if this one has stood its time, and answers how long the one
    /// it shows now stands. None where nothing comes after it, or it is not there yet: `shown_by`
    /// then waits for it.
    fn go_to(&mut self, clock: Duration, shown_by: ShownBy) -> Option<Duration> {
        let mut stands_until =
            (self.stands_until).unwrap_or_else(|| clock + Duration::from(self.shown.delay()));
        let is_due = clock >= stands_until;
        self.next = match mem::replace(&mut self.next, Next::Never) {
            Next::Decoded(frame, rest) if is_due => {
                let lasts = Duration::from(frame.delay());
                let on_pace = stands_until + lasts;
                stands_until = match on_pace > clock {
                    true => on_pace,
                    false => clock + lasts,
                };
                self.shown = frame;
                self.shown_before += 1;
                Next::Undecoded(rest)
            }
            next => next,
        };
        self.stands_until = Some(stands_until);
        if matches!(self.next, Next::Never) {
            return None;
        }
        let rests = stands_until.saturating_sub(clock);
        if !rests.is_zero() {
            return Some(rests);
        }
        if !self.awaiting.contains(&shown_by) {
            self.awaiting.push(shown_by);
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

    fn decoded(&mut self, next: Option<Frame>, rest: Upcoming) -> SmallVec<[ShownBy; 1]> {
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
    shown_by: ShownBy,
    cx: &App,
) -> Option<Duration> {
    let mut reel = image.reel()?.lock();
    let rests = reel.go_to(clock, shown_by);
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
            for (window, view) in awaiting.into_iter().flatten() {
                cx.update_window(window, |_, window, _| window.moved(view))
                    .ok();
            }
        })
        .detach();
    }
    rests
}
