//! The keys and presses a view took and has not answered yet. What is typed after one waits
//! (`Window::hold_keyboard`) until the answer has reached the window: its frame landed, and the focus
//! moved where it says. An answer that first has something measured (`render::MeasuredFirst`) goes on in
//! what the view answers to the measure.
//!
//! What is typed once a pane was given the keys whose view is only starting waits the same way
//! ([`KeysWait::starts`]), or a name typed into a tab just opened would lose its first letters.

use gpui_kit::{KeyboardHold, Task};

/// The holds of what was taken, by how far their answers are. A hold let go of here ends its wait.
#[derive(Default)]
pub(super) struct KeysWait {
    asked: Vec<KeyboardHold>,
    answering: Vec<KeyboardHold>,
    undrawn: Vec<KeyboardHold>,
    /// Of what was just drawn, until the view was told of all that the draw found.
    drawn: Vec<KeyboardHold>,
    /// Of a view that has yet to draw what it opens with (`View::is_opening`), until its next tick begins.
    starts: Option<KeyboardHold>,
    /// The same hold while that tick is out. It waits for the next as well if the view still opens and
    /// goes on soon (`View::goes_on_soon`).
    starts_in_this_tick: Option<KeyboardHold>,
    past_a_slice: Option<Task<()>>,
}

impl KeysWait {
    pub(super) fn ask(&mut self, hold: KeyboardHold) {
        self.asked.push(hold);
    }

    /// The pane of a view was given the keys before the view drew what it opens with. Its next tick
    /// `is_out` or still to begin.
    pub(super) fn starts(&mut self, hold: KeyboardHold, is_out: bool) {
        if is_out {
            self.answering.push(hold.clone());
            self.starts_in_this_tick = Some(hold);
        } else {
            self.starts = Some(hold);
        }
    }

    pub(super) fn is_for_a_start(&self) -> bool {
        self.starts.is_some() || self.starts_in_this_tick.is_some()
    }

    pub(super) fn is_for_an_answer(&self) -> bool {
        !(self.asked.is_empty() && self.answering.is_empty())
    }

    pub(super) fn answered_by_the_tick_that_begins(&mut self) {
        self.answering.append(&mut self.asked);
        self.starts_in_this_tick = self.starts.take();
        self.answering.extend(self.starts_in_this_tick.clone());
    }

    /// The tick that began landed, and the view still `opens`, in a next one that comes soon.
    pub(super) fn tick_landed(&mut self, opens: bool) {
        self.starts = (self.starts_in_this_tick.take()).filter(|_| opens);
    }

    /// Something else stands where the view would, for now if it still `loads`: as until a view that
    /// starts has heard the route it was opened with, which its second tick tells it.
    pub(super) fn stood_in_for(&mut self, loads: bool) {
        let waited = std::mem::take(self);
        if loads {
            self.starts = waited.starts;
            self.starts_in_this_tick = waited.starts_in_this_tick;
            self.past_a_slice = waited.past_a_slice;
        }
    }

    pub(super) fn answers_landed(&mut self) -> Vec<KeyboardHold> {
        std::mem::take(&mut self.answering)
    }

    pub(super) fn end_with_the_draw(&mut self, holds: Vec<KeyboardHold>) {
        self.undrawn = holds;
    }

    pub(super) fn end_undrawn(&mut self) {
        self.undrawn.clear();
    }

    /// Whether what was drawn answers anything. It ends as the view was told of the draw.
    pub(super) fn drawn(&mut self) -> bool {
        self.drawn.append(&mut self.undrawn);
        !self.drawn.is_empty()
    }

    pub(super) fn told_of_the_draw(&mut self) {
        self.drawn.clear();
    }

    /// One draw may tell of several places, each in a turn of its own.
    pub(super) fn wait_for_the_measure(&mut self) {
        self.asked.extend(self.drawn.iter().cloned());
    }

    pub(super) fn wait_for_no_turn(&mut self) {
        self.asked.clear();
        (self.starts, self.starts_in_this_tick) = (None, None);
    }

    pub(super) fn end_past_a_slice(&mut self, past: Option<Task<()>>) {
        self.past_a_slice = past;
    }
}
