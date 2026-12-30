//! A picture that moves, as it plays. It holds the frame it shows and the one after it, which is
//! decoded off the UI thread while the one before it shows, so how long it runs costs no memory. Sent
//! elsewhere it shows the frame there and goes on from it, and held it stands, wherever it is drawn.

use crate::{AnyWindowHandle, App, AppContext as _, EntityId, RenderImage};
use image::Frame;
use smallvec::SmallVec;
use std::{mem, sync::Arc, time::Duration};

/// The frames of an image that moves, round after round, each made as it is asked for.
pub trait MovingFrames: Send + 'static {
    /// How long one round of them takes, as far as is known by now.
    fn lasts(&self) -> Duration;
    /// The next one and where in the round it begins, or none where they end for good.
    fn next(&mut self) -> Option<(Duration, Frame)>;
    /// Has the frame that shows `at` into a round come next.
    fn go_to(&mut self, at: Duration);
}

/// Where in a round each of its frames begins.
#[derive(Clone, Debug, Default)]
pub struct FrameTimes {
    begins: Vec<Duration>,
    lasts: Duration,
}

impl FrameTimes {
    /// Of frames that stand so long each.
    pub fn of(delays: impl IntoIterator<Item = Duration>) -> Self {
        let mut times = Self::default();
        for delay in delays {
            times.begins.push(times.lasts);
            times.lasts += delay;
        }
        times
    }

    /// How long the round takes.
    pub fn lasts(&self) -> Duration {
        self.lasts
    }

    /// How many frames it has.
    pub fn frames(&self) -> usize {
        self.begins.len()
    }

    /// Where a frame of it begins, counted from 0.
    pub fn begins(&self, frame: usize) -> Option<Duration> {
        self.begins.get(frame).copied()
    }

    /// Which frame of it shows then, the last one past its end.
    pub fn showing(&self, at: Duration) -> usize {
        let begun = self.begins.partition_point(|begins| *begins <= at);
        begun.saturating_sub(1)
    }

    /// The same without what comes after its first `frames`.
    pub fn first(mut self, frames: usize) -> Self {
        self.lasts = self.begins(frames).unwrap_or(self.lasts);
        self.begins.truncate(frames);
        self
    }
}

/// The frames of an image that holds them all.
pub(crate) struct HeldFrames {
    frames: Vec<Frame>,
    times: FrameTimes,
    next: usize,
}

impl HeldFrames {
    pub(crate) fn new(frames: Vec<Frame>) -> Self {
        Self {
            times: FrameTimes::of(frames.iter().map(delay)),
            frames,
            next: 0,
        }
    }
}

impl MovingFrames for HeldFrames {
    fn lasts(&self) -> Duration {
        self.times.lasts()
    }

    fn next(&mut self) -> Option<(Duration, Frame)> {
        let next = self.next;
        self.next = (next + 1) % self.frames.len().max(1);
        Some((self.times.begins(next)?, self.frames.get(next)?.clone()))
    }

    fn go_to(&mut self, at: Duration) {
        self.next = self.times.showing(at);
    }
}

/// Where an image that moves is in its round, and how long the whole of it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayedTo {
    /// From the beginning of the round.
    pub at: Duration,
    /// Of one round.
    pub lasts: Duration,
    /// Whether it was told to stand there ([`RenderImage::holds`]).
    pub is_held: bool,
}

/// An image that moves, in one place that draws it.
pub struct MovingImage {
    /// The image, which is at one frame in every such place.
    pub image: Arc<RenderImage>,
    /// Whether it plays in this one. Where it does not it stands, but for going where it is sent.
    pub plays: bool,
}

type Upcoming = Box<dyn MovingFrames>;

/// The frame after the one a picture shows.
enum Next {
    /// Nobody asked for it yet.
    Undecoded(Upcoming),
    /// On its way from the background: the one after it, or the one where it was sent.
    Decoding(Option<Duration>),
    /// Shown as soon as the one before it has stood its time.
    Decoded((Duration, Frame), Upcoming),
    /// There is none: the frame it shows stands for good.
    Never,
}

/// How long the frame a picture shows has yet to stand.
#[derive(Clone, Copy)]
enum Stands {
    /// For so long, once it plays.
    For(Duration),
    /// Until then, on [`App::motion_clock`].
    Until(Duration),
}

/// A view a picture is painted by.
pub(crate) type ShownBy = (AnyWindowHandle, EntityId);

type Awaiting = SmallVec<[ShownBy; 1]>;

/// The frame a picture shows, when it is over, and which views wait for another.
pub(crate) struct Reel {
    shown: Frame,
    shown_before: usize,
    begins: Duration,
    lasts: Duration,
    stands: Stands,
    is_held: bool,
    /// Where it was sent, until the frame there is shown.
    sent_to: Option<Duration>,
    next: Next,
    awaiting: Awaiting,
}

fn delay(frame: &Frame) -> Duration {
    frame.delay().into()
}

/// The frame where it was sent, else the one that comes next.
fn decode(upcoming: &mut Upcoming, sent_to: Option<Duration>) -> Option<(Duration, Frame)> {
    if let Some(at) = sent_to {
        upcoming.go_to(at);
    }
    upcoming.next()
}

impl Reel {
    pub(crate) fn new(
        (begins, shown): (Duration, Frame),
        next: (Duration, Frame),
        upcoming: Upcoming,
    ) -> Self {
        Self {
            stands: Stands::For(delay(&shown)),
            shown,
            shown_before: 0,
            begins,
            lasts: upcoming.lasts(),
            is_held: false,
            sent_to: None,
            next: Next::Decoded(next, upcoming),
            awaiting: SmallVec::new(),
        }
    }

    pub(crate) fn shown(&self) -> (usize, &Frame) {
        (self.shown_before, &self.shown)
    }

    pub(crate) fn into_shown(self) -> Frame {
        self.shown
    }

    /// Where it was sent counts from the moment it was.
    pub(crate) fn played_to(&self, clock: Duration) -> PlayedTo {
        let over = delay(&self.shown).saturating_sub(self.rests(clock));
        PlayedTo {
            at: self.sent_to.unwrap_or(self.begins + over),
            lasts: self.lasts,
            is_held: self.is_held,
        }
    }

    fn rests(&self, clock: Duration) -> Duration {
        match self.stands {
            Stands::For(rests) => rests,
            Stands::Until(until) => until.saturating_sub(clock),
        }
    }

    /// Shows `frame` as it is `at` into the round.
    fn shows(&mut self, (begins, frame): (Duration, Frame), at: Duration) {
        self.stands = Stands::For((begins + delay(&frame)).saturating_sub(at));
        self.begins = begins;
        self.shown = frame;
        self.shown_before += 1;
    }

    /// Shows the frame after this one if this one has stood its time, and answers how long the one
    /// it shows now stands. None where it is held or nothing comes after it, or what comes is not
    /// there yet: `shown_by` is then drawn again as that changes.
    fn go_on(&mut self, clock: Duration, shown_by: ShownBy) -> Option<Duration> {
        let rests = match self.is_held || self.sent_to.is_some() {
            true => Duration::ZERO,
            false => self.plays(clock),
        };
        if matches!(self.next, Next::Never) {
            return None;
        }
        if !rests.is_zero() {
            return Some(rests);
        }
        if !self.awaiting.contains(&shown_by) {
            self.awaiting.push(shown_by);
        }
        None
    }

    fn plays(&mut self, clock: Duration) -> Duration {
        let mut until = match self.stands {
            Stands::For(rests) => clock + rests,
            Stands::Until(until) => until,
        };
        let is_due = clock >= until;
        self.next = match mem::replace(&mut self.next, Next::Never) {
            Next::Decoded((begins, frame), upcoming) if is_due => {
                let lasts = delay(&frame);
                let on_pace = until + lasts;
                until = match on_pace > clock {
                    true => on_pace,
                    false => clock + lasts,
                };
                self.shows((begins, frame), begins);
                Next::Undecoded(upcoming)
            }
            next => next,
        };
        self.stands = Stands::Until(until);
        until.saturating_sub(clock)
    }

    /// Answers which views then have to be drawn again.
    pub(crate) fn holds(&mut self, is_held: bool, clock: Duration) -> Awaiting {
        let was_held = mem::replace(&mut self.is_held, is_held);
        match (was_held, is_held) {
            (false, true) => {
                self.stands = Stands::For(self.rests(clock));
                Awaiting::new()
            }
            (true, false) => mem::take(&mut self.awaiting),
            _ => Awaiting::new(),
        }
    }

    pub(crate) fn go_to(&mut self, at: Duration) -> Awaiting {
        self.sent_to = Some(at.min(self.lasts));
        self.arrives();
        mem::take(&mut self.awaiting)
    }

    /// Goes there at once, on a thread that may wait for it.
    pub(crate) fn begins_at(&mut self, at: Duration) {
        self.go_to(at);
        while let Some((mut upcoming, sent_to)) = self.starts_decoding() {
            let next = decode(&mut upcoming, sent_to);
            self.decoded(next, upcoming);
        }
    }

    /// Is where it was sent if one of the two frames it holds is the one there: nothing is decoded for
    /// that. While the frame of another place is on its way, that one comes first.
    fn arrives(&mut self) {
        let is_going = matches!(self.next, Next::Decoding(Some(_)));
        let Some(at) = self.sent_to.filter(|_| !is_going) else {
            return;
        };
        let lasts = self.lasts;
        let shows_it = |begins: Duration, frame: &Frame| {
            let over = begins + delay(frame);
            begins <= at && (at < over || over >= lasts)
        };
        if shows_it(self.begins, &self.shown) {
            let over = self.begins + delay(&self.shown);
            self.stands = Stands::For(over.saturating_sub(at));
            self.sent_to = None;
            return;
        }
        self.next = match mem::replace(&mut self.next, Next::Never) {
            Next::Decoded((begins, frame), upcoming) if shows_it(begins, &frame) => {
                self.shows((begins, frame), at);
                self.sent_to = None;
                Next::Undecoded(upcoming)
            }
            next => next,
        };
    }

    /// The frames to come, and where to first, where it was sent.
    fn starts_decoding(&mut self) -> Option<(Upcoming, Option<Duration>)> {
        let sent_to = self.sent_to;
        match mem::replace(&mut self.next, Next::Decoding(sent_to)) {
            Next::Undecoded(upcoming) => Some((upcoming, sent_to)),
            Next::Decoded(_, upcoming) if sent_to.is_some() => Some((upcoming, sent_to)),
            next => {
                self.next = next;
                None
            }
        }
    }

    /// Takes in the frame that was decoded. One it was sent to is shown at once, though it was sent on
    /// from there meanwhile, so it goes along with a hand that drags it.
    fn decoded(&mut self, next: Option<(Duration, Frame)>, upcoming: Upcoming) -> Awaiting {
        let was_sent = self.sent_to.is_some();
        self.lasts = upcoming.lasts();
        self.next = match (next, mem::replace(&mut self.next, Next::Never)) {
            (None, _) => {
                self.sent_to = None;
                Next::Never
            }
            (Some(there), Next::Decoding(Some(at))) => {
                self.shows(there, at);
                self.sent_to = self.sent_to.filter(|newest| *newest != at);
                Next::Undecoded(upcoming)
            }
            (Some(next), _) => Next::Decoded(next, upcoming),
        };
        self.arrives();
        match self.is_held && !was_sent {
            true => Awaiting::new(),
            false => mem::take(&mut self.awaiting),
        }
    }
}

/// Has an image go on in this drawing of it by `shown_by`, and answers how long it then looks so.
pub(crate) fn go_on(
    MovingImage { image, plays }: &MovingImage,
    clock: Duration,
    shown_by: ShownBy,
    cx: &App,
) -> Option<Duration> {
    let mut reel = image.reel()?.lock();
    if !*plays && reel.sent_to.is_none() {
        return None;
    }
    let rests = reel.go_on(clock, shown_by);
    if let Some((mut upcoming, sent_to)) = reel.starts_decoding() {
        let decoded = cx
            .background_executor()
            .spawn(async move { (decode(&mut upcoming, sent_to), upcoming) });
        let image = Arc::downgrade(image);
        cx.spawn(async move |cx| {
            let (next, upcoming) = decoded.await;
            let awaiting = image
                .upgrade()
                .and_then(|image| Some(image.reel()?.lock().decoded(next, upcoming)));
            for (window, view) in awaiting.into_iter().flatten() {
                cx.update_window(window, |_, window, _| window.moved(view))
                    .ok();
            }
        })
        .detach();
    }
    rests
}

/// Has the views that wait for an image drawn again, once whatever is drawn now is.
pub(crate) fn draws_again(awaiting: Awaiting, cx: &mut App) {
    if awaiting.is_empty() {
        return;
    }
    cx.defer(move |cx| {
        for (window, view) in awaiting {
            cx.update_window(window, |_, window, _| window.moved(view))
                .ok();
        }
    });
}
