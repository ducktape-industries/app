//! What gpui tells of the draws of a test's own windows, on the test's thread.

use gpui_kit::{App, DrawTeller, Whole};
use std::cell::RefCell;

#[derive(Debug)]
pub struct Told {
    pub asked_by: Vec<&'static str>,
    pub whole: Option<Whole>,
    pub views: usize,
}

thread_local! {
    static TOLD: RefCell<Vec<Told>> = const { RefCell::new(Vec::new()) };
}

pub fn listen(cx: &mut App) {
    cx.tell_of_draws(DrawTeller {
        wants: || true,
        drew: |drew| {
            let told = Told {
                asked_by: drew.asked_by.to_vec(),
                whole: drew.whole,
                views: drew.views,
            };
            TOLD.with_borrow_mut(|all| all.push(told));
        },
        showed: |_| {},
    });
}

pub fn drawn() -> Vec<Told> {
    TOLD.take()
}

pub fn drawn_for(what: &str) -> Vec<Option<Whole>> {
    (drawn().into_iter())
        .filter(|told| told.asked_by.contains(&what))
        .map(|told| told.whole)
        .collect()
}
