//! The host of a shell with no first opening, as a browser's: who opens the app there has come to a network already.

use gpui_kit::{App, Context, Entity, EventEmitter, IntoElement, Pixels, Render, Window, div};

use crate::session::{Prefs, Screen, Slice};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Uncovered,
    Gone,
}

/// None is ever made.
pub enum Intro {}

impl EventEmitter<Step> for Intro {}

impl Intro {
    pub fn waiting(
        _: &Entity<Slice<Prefs>>,
        _: &Entity<Slice<Screen>>,
        _: Pixels,
        _: &mut Window,
        _: &mut App,
    ) -> Option<Entity<Self>> {
        None
    }

    pub fn covers(&self) -> bool {
        false
    }
}

impl Render for Intro {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
