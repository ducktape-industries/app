//! What a person did that shows no word of its own (a copy, a network moved, the size of text): said once, politely,
//! in the window in front. Each window's root draws a [`Voice`], which nobody sees and whose node is a new one each
//! time, so the same words are said again.

use ducktape_host::copies::Copies;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Default)]
struct Spoken {
    nth: u64,
    said: Option<(WindowId, Words)>,
}

impl Global for Spoken {}

pub(super) fn say(said: Words, cx: &mut App) {
    let Some(window) = cx.active_window() else {
        return;
    };
    let spoken = cx.default_global::<Spoken>();
    spoken.nth += 1;
    spoken.said = Some((window.window_id(), said));
}

/// `text` on the clipboard for the control `copies` is of, and the word that it is, or why it is not.
pub(super) fn copy(copies: &Copies, text: String, cx: &mut App) {
    copies.copy(text, cx, |written, cx| {
        let said = match written {
            Ok(()) => ducktape_host::locale::says(cx, "Copied", "복사됨"),
            Err(why) => why.of(Tongue::of(cx)).clone(),
        };
        say(said, cx)
    });
}

pub(super) struct Voice {
    window: WindowId,
    _hears: Subscription,
}

impl Voice {
    pub(super) fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        Self {
            window: window.window_handle().window_id(),
            _hears: cx.observe_global::<Spoken>(|_, cx| cx.notify()),
        }
    }
}

impl Render for Voice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let spoken = cx.try_global::<Spoken>();
        let here = spoken.and_then(|spoken| {
            let (window, said) = spoken.said.as_ref()?;
            (*window == self.window).then(|| (spoken.nth, said.clone()))
        });
        div()
            .absolute()
            .top_0()
            .left_0()
            .size(px(1.))
            .overflow_hidden()
            .when_some(here, |place, (nth, said)| {
                place.child(crate::a11y::live(
                    div().id(("spoken", nth)).size_full(),
                    Role::Status,
                    accesskit::Live::Polite,
                    said,
                ))
            })
    }
}
