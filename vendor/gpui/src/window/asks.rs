//! What had the window draw, how much of it was drawn for that and how long it took, told to whoever
//! the app names (`App::tell_of_draws`). The clock is read only for one that wants to be told.

use crate::App;
use gpui_scheduler::Instant;
use smallvec::SmallVec;
use std::{cell::Cell, marker::PhantomData, time::Duration};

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
    /// `Window::refresh` asked for it.
    Refreshed,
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
    /// What a part moved or reached lies in no part around it.
    Outgrew,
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

    pub(super) fn drew(self, asked_by: AskedBy, whole: Option<Whole>, views: usize) -> DrawTeller {
        (self.teller.drew)(Drew {
            asked_by: &asked_by.0,
            whole,
            views,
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
