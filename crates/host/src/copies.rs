//! What a person copies at one of the app's own controls: a view's copies are `runtime/clipboard.rs`'s.
//! A browser answers a write late and may refuse it, so nothing here says that a text was copied before
//! the clipboard has it.
use crate::locale::{Phrase, Words, phrase, says};
use crate::motion::done_for_a_moment;
use futures::FutureExt as _;
use gpui_kit::{
    App, ClipboardItem, ClipboardWriteError, Div, Entity, Hsla, ParentElement as _, SharedString,
    Styled as _, Window, div,
};

/// Why a text is not on the clipboard, and what gets it there. The log keeps the platform's own
/// words.
pub(crate) fn why(refusal: &ClipboardWriteError) -> Phrase {
    tracing::warn!(target: "ducktape::app", reason = "copy_refused", %refusal, "nothing was copied");
    match refusal {
        ClipboardWriteError::Denied(_) => phrase(
            "The browser did not let this page copy. Press copy again.",
            "브라우저가 이 페이지의 복사를 막았습니다. 복사를 다시 눌러 주세요.",
        ),
        ClipboardWriteError::Unavailable => phrase(
            "The browser lets no page at this address copy.",
            "브라우저가 이 주소의 페이지에는 복사를 허용하지 않습니다.",
        ),
        ClipboardWriteError::UnsupportedContent => phrase(
            "The browser cannot copy this.",
            "브라우저가 이것은 복사하지 못합니다.",
        ),
    }
}

/// `text` onto the clipboard. `heard` is told once it is there, or why it is not: at once where the
/// platform takes it at once, as every one but a browser does.
pub fn copy(
    text: String,
    cx: &mut App,
    heard: impl FnOnce(Result<(), Phrase>, &mut App) + 'static,
) {
    let mut written = cx.write_to_clipboard_async(ClipboardItem::new_string(text));
    match (&mut written).now_or_never() {
        Some(written) => heard(written.map_err(|refusal| why(&refusal)), cx),
        None => cx
            .spawn(async move |cx| {
                let written = written.await.map_err(|refusal| why(&refusal));
                cx.update(|cx| heard(written, cx));
            })
            .detach(),
    }
}

#[derive(Clone, Copy, Default)]
struct Answered {
    times: u64,
    is_refused: bool,
}

/// How often what was asked to be copied at a control was answered, and how the last was, known for as
/// long as the control is drawn.
#[derive(Clone)]
pub struct Copies(Entity<Answered>);

impl Copies {
    pub fn of(id: &SharedString, window: &mut Window, cx: &mut App) -> Self {
        Self(window.use_keyed_state(id.clone(), cx, |_, _| Answered::default()))
    }

    /// Copies `text`; `heard` is told as [`copy`] tells it.
    pub fn copy(
        &self,
        text: String,
        cx: &mut App,
        heard: impl FnOnce(&Result<(), Phrase>, &mut App) + 'static,
    ) {
        let answered = self.0.clone();
        copy(text, cx, move |written, cx| {
            heard(&written, cx);
            answered.update(cx, |answered, cx| {
                answered.times += 1;
                answered.is_refused = written.is_err();
                cx.notify()
            });
        });
    }

    pub fn times(&self, cx: &App) -> u64 {
        self.0.read(cx).times
    }

    /// The last answer in a word.
    pub fn said(&self, cx: &App) -> Words {
        match self.0.read(cx).is_refused {
            true => says(cx, "Failed", "실패"),
            false => says(cx, "Copied", "복사됨"),
        }
    }

    /// The last answer over what `rests` there, for a moment from each: `done`, or `failed` for one the
    /// clipboard refused.
    pub fn mark(&self, done: Div, failed: Div, rests: Div, cx: &App) -> Div {
        let Answered { times, is_refused } = *self.0.read(cx);
        done_for_a_moment(times, if is_refused { failed } else { done }, rests)
    }

    /// The last answer in a word, drawn: the control's own name says what it copies.
    pub fn word(&self, cx: &App) -> Div {
        div().child(crate::a11y::said_otherwise(div().child(self.said(cx))))
    }

    /// `rests`, giving way to the word of the last answer for a moment, a refused one in `danger`, in
    /// room for either.
    pub fn word_over(&self, rests: Words, danger: Hsla, cx: &App) -> Div {
        let word = || self.word(cx).flex().justify_center();
        let room = div().h_0().overflow_hidden().invisible();
        self.mark(word(), word().text_color(danger), div().child(rests), cx)
            .flex()
            .flex_col()
            .items_center()
            .child(room.child(self.said(cx)))
    }
}
