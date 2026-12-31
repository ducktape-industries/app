//! A row that says whom somebody can bring to the network, and opens where that is done.

use crate::shell::ink::{self, BODY, Ink, Kind, button, sans, words};
use ducktape_host::locale::Words;
use gpui_kit::*;

/// `how` says how they come in, for a row that stands where nothing else does.
pub(super) fn way_in(
    id: &'static str,
    who: Words,
    how: Option<Words>,
    opens: Words,
    run: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> Div {
    let part = |part: &str| SharedString::from(format!("{id}/{part}"));
    let how = how.map(|how| ink::note(part("how"), how, ink.muted));
    let said = div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x(px(12.))
        .child(sans(500, BODY).child(words(part("who"), who)))
        .children(how);
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(said)
        .child(button(id, opens, Kind::Small, run, false, ink))
}
