//! What had the window draw, how much of it was drawn for that and how long it took, told to whoever
//! the app names (`App::tell_of_draws`). The clock is read only for one that wants to be told.

use crate::App;
use gpui_scheduler::Instant;
use smallvec::SmallVec;
use std::{cell::Cell, marker::PhantomData, panic::Location, time::Duration};

thread_local! {
    static ASKS: Cell<&'static str> = const { Cell::new("app") };
}

/// Says what marks views as long as it is held. See [`asking`].
#[must_use = "what is marked is said to be so by this only while it is held"]
pub struct Asking {
    before: &'static str,
    _on_this_thread: PhantomData<*const ()>,
}

/// Has every view marked from here on be drawn for `what`, until the answer is dropped. The one
/// asked last is who is told of.
pub fn asking(what: &'static str) -> Asking {
    Asking {
        before: ASKS.replace(what),
        _on_this_thread: PhantomData,
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        ASKS.set(self.before);
    }
}

/// What a draw is for, each once.
#[derive(Default)]
pub(super) struct AskedBy(SmallVec<[&'static str; 4]>);

impl AskedBy {
    pub(super) fn ask(&mut self) {
        self.add(ASKS.get());
    }

    pub(super) fn join(&mut self, others: Self) {
        others.0.into_iter().for_each(|what| self.add(what));
    }

    fn add(&mut self, what: &'static str) {
        if !self.0.contains(&what) {
            self.0.push(what);
        }
    }
}

/// Why a draw was of the whole window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// `Window::refresh` or `App::refresh_windows` asked for it, from here.
    Refreshed(&'static Location<'static>),
    /// The window was not drawn before.
    First,
    /// Other keys than those of the last draw.
    Focus,
    /// The window came to the front or left it.
    Active,
    /// A reader came.
    ReadAloud,
    /// A font came.
    Fonts,
    /// Another size, scale or text size.
    Size,
    /// The inspector or the frame overlay lies over the window.
    Overlaid,
    /// The window was asked to draw, and no view in it was marked.
    Unmarked,
    /// A view that was marked, or what read an entity that was, lies in none that keeps its drawing.
    Unkept,
    /// What a part moved or is drawn along with lies in no part around it.
    Outgrew,
    /// A part draws what only the window holds: a deferred element or a tooltip.
    OfTheWindow,
    /// The pointer came to a view or left it once more, by how it was drawn for that.
    Pointed,
    /// A view that was marked stands in two places, of which one alone is known, so every view is
    /// drawn.
    InTwoPlaces,
}

/// Why something drawn in a draw was given up, which is then all drawn again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaveUp {
    /// It took something of the last frame that was wrong, and is drawn once more without it.
    Stale,
    /// A part moved or resized what is around it.
    Moved,
    /// A part and another view draw some of each other.
    DrawnIn,
    /// A part scrolls to something, in a scroller around it.
    Scrolls,
    /// A part drew the control that has the keys for the first time, which a scroller around it
    /// brings into sight.
    Seen,
    /// What a reader is told of a part does not fit what it is told around it.
    ReadAloud,
    /// A stop of the Tab key came to a part or left it, which a scroller around it goes by.
    Stops,
    /// A font came as a part was drawn.
    Fonts,
    /// A part has something only the window holds: a deferred element, a tooltip, a node at the root
    /// of what a reader is told, or what the pointer comes to or leaves outside every part.
    OfTheWindow,
}

/// One drawing within a draw, of a part or of the window, that was given up.
#[derive(Debug)]
pub struct GivenUp {
    pub why: GaveUp,
    /// How many views rendered in it.
    pub views: usize,
    pub took: Duration,
}

/// What was given up in the draw that goes on. Kept only for one that is told of.
#[derive(Default)]
pub(super) struct Tries {
    is_told_of: bool,
    began: Option<(Instant, usize)>,
    given_up: Vec<GivenUp>,
}

impl Tries {
    pub(super) fn told(is_told_of: bool) -> Self {
        Self {
            is_told_of,
            ..Self::default()
        }
    }

    /// Something is drawn from here on, with `views` rendered before it.
    pub(super) fn begin(&mut self, views: usize) {
        self.began = self.is_told_of.then(|| (Instant::now(), views));
    }

    pub(super) fn give_up(&mut self, why: GaveUp, views: usize) {
        let given_up = self.began.take().map(|(began, before)| GivenUp {
            why,
            views: views - before,
            took: began.elapsed(),
        });
        self.given_up.extend(given_up);
    }
}

/// One draw of a window, all its passes together: one that finds a view drawn wrong draws that view
/// once more before anything is shown.
#[derive(Debug)]
pub struct Drew<'a> {
    /// What it was for, each once: an input's `PlatformInput::kind_name`, `text`, `motion`,
    /// `next_frame`, `window`, what the app says by [`asking`], or `app`.
    pub asked_by: &'a [&'static str],
    /// Why all of the window was drawn, in the first pass that did. None where only the parts that
    /// changed were.
    pub whole: Option<Whole>,
    /// How many views rendered in it.
    pub views: usize,
    /// What was drawn in it and given up, in turn.
    pub given_up: &'a [GivenUp],
    /// From its start until the frame stood ready to be shown.
    pub took: Duration,
}

/// What was drawn since the last time, handed to the platform to show.
#[derive(Debug)]
pub struct Showed {
    /// Whether all of the window was shown again.
    pub is_whole: bool,
    /// The processor time of the call that handed it over.
    pub took: Duration,
}

/// Who is told of each draw. See [`App::tell_of_draws`].
#[derive(Clone, Copy)]
pub struct DrawTeller {
    /// Asked before each draw. One it says no to is not timed.
    pub wants: fn() -> bool,
    /// Told of each draw once it is over.
    pub drew: fn(Drew<'_>),
    /// Told each time the platform was handed what to show.
    pub showed: fn(Showed),
}

impl App {
    /// Has `teller` told of each draw of each window.
    pub fn tell_of_draws(&mut self, teller: DrawTeller) {
        self.draw_teller = Some(teller);
    }
}

/// A draw that is told of, while it goes on.
pub(super) struct Timed {
    teller: DrawTeller,
    began: Instant,
}

impl Timed {
    pub(super) fn begin(teller: Option<DrawTeller>) -> Option<Self> {
        let teller = teller.filter(|teller| (teller.wants)())?;
        Some(Self {
            teller,
            began: Instant::now(),
        })
    }

    pub(super) fn drew(
        self,
        asked_by: AskedBy,
        whole: Option<Whole>,
        views: usize,
        tries: Tries,
    ) -> DrawTeller {
        (self.teller.drew)(Drew {
            asked_by: &asked_by.0,
            whole,
            views,
            given_up: &tries.given_up,
            took: self.began.elapsed(),
        });
        self.teller
    }

    pub(super) fn showed(self, is_whole: bool) {
        (self.teller.showed)(Showed {
            is_whole,
            took: self.began.elapsed(),
        });
    }
}
