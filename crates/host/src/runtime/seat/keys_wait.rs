//! The keys and presses a view took and has not answered yet. What is typed after one waits
//! (`Window::hold_keyboard`) until the answer has reached the window: its frame landed, and the focus
//! moved where it says.

use gpui_kit::{KeyboardHold, Task};

/// The holds of what was taken, by how far their answers are. A hold let go of here ends its wait.
#[derive(Default)]
pub(super) struct KeysWait {
    asked: Vec<KeyboardHold>,
    answering: Vec<KeyboardHold>,
    undrawn: Vec<KeyboardHold>,
    past_a_slice: Option<Task<()>>,
}

impl KeysWait {
    pub(super) fn ask(&mut self, hold: KeyboardHold) {
        self.asked.push(hold);
    }

    pub(super) fn is_for_an_answer(&self) -> bool {
        !(self.asked.is_empty() && self.answering.is_empty())
    }

    pub(super) fn answered_by_the_tick_that_begins(&mut self) {
        self.answering.append(&mut self.asked);
    }

    pub(super) fn answers_landed(&mut self) -> Vec<KeyboardHold> {
        std::mem::take(&mut self.answering)
    }

    pub(super) fn end_with_the_draw(&mut self, holds: Vec<KeyboardHold>) {
        self.undrawn = holds;
    }

    pub(super) fn drawn(&mut self) {
        self.undrawn.clear();
    }

    pub(super) fn wait_for_no_turn(&mut self) {
        self.asked.clear();
    }

    pub(super) fn end_past_a_slice(&mut self, past: Option<Task<()>>) {
        self.past_a_slice = past;
    }
}
