//! What a person copies at one of the app's own controls: a view's copies are `runtime/clipboard.rs`'s.
//! A browser answers a write late and may refuse it, so nothing here says that a text was copied before
//! the clipboard has it.
use crate::locale::{Phrase, Words, phrase, says};
use crate::motion::done_for_a_moment;
use futures::FutureExt as _;
use gpui_kit::{
    AnimationClock, App, ClipboardItem, ClipboardWriteError, Div, Entity, Hsla,
    InteractiveElement as _, ParentElement as _, SharedString, Stateful, Styled as _, Window, div,
};

/// Why a text is not on the clipboard, and what gets it there. The log keeps the platform's own
/// words.
pub(crate) fn why(refusal: &ClipboardWriteError) -> Phrase {
    tracing::warn!(target: "ducktape::app", reason = "copy_refused", %refusal, "nothing was copied");
    match refusal {
        ClipboardWriteError::Denied(_) => phrase(
            "This was not copied. Press copy again.",
            "복사되지 않았습니다. 복사를 다시 눌러 주세요.",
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

#[derive(Default)]
struct Answered {
    times: u64,
    is_refused: bool,
    value: Option<Words>,
    mark: AnimationClock,
}

/// How often what was asked to be copied at a control was answered, and how the last was, known for as
/// long as the control is drawn. `value` is what stands there to be copied, as it is shown, where the
/// control stands for one: the value that was copied stays in place of a newer one while its mark stands.
#[derive(Clone)]
pub struct Copies {
    answered: Entity<Answered>,
    value: Option<Words>,
}

impl Copies {
    pub fn of(id: &SharedString, window: &mut Window, cx: &mut App) -> Self {
        Self {
            answered: window.use_keyed_state(id.clone(), cx, |_, _| Answered::default()),
            value: None,
        }
    }

    pub fn of_value(id: &SharedString, shown: Words, window: &mut Window, cx: &mut App) -> Self {
        Self {
            value: Some(shown),
            ..Self::of(id, window, cx)
        }
    }

    /// Copies `text`; `heard` is told as [`copy`] tells it.
    pub fn copy(
        &self,
        text: String,
        cx: &mut App,
        heard: impl FnOnce(&Result<(), Phrase>, &mut App) + 'static,
    ) {
        let Self { answered, value } = self.clone();
        copy(text, cx, move |written, cx| {
            heard(&written, cx);
            answered.update(cx, |answered, cx| {
                *answered = Answered {
                    times: answered.times + 1,
                    is_refused: written.is_err(),
                    value,
                    mark: AnimationClock::default(),
                };
                cx.notify()
            });
        });
    }

    pub fn times(&self, cx: &App) -> u64 {
        self.answered.read(cx).times
    }

    /// The last answer in a word.
    pub fn said(&self, cx: &App) -> Words {
        match self.answered.read(cx).is_refused {
            true => says(cx, "Failed", "실패"),
            false => says(cx, "Copied", "복사됨"),
        }
    }

    /// The last answer over what `rests` there, for a moment from each: `done`, or `failed` for one the
    /// clipboard refused.
    pub fn mark(&self, done: Div, failed: Div, rests: Div, cx: &App) -> Div {
        let answered = self.answered.read(cx);
        let mark = match answered.is_refused {
            true => failed,
            false => done,
        };
        match answered.times {
            0 => div().relative().flex_none().child(rests),
            _ => done_for_a_moment(&answered.mark, mark, rests),
        }
    }

    pub fn value(&self, drawn: impl Fn(Words) -> Div, cx: &App) -> Stateful<Div> {
        let answered = self.answered.read(cx);
        let copied = (answered.value.clone()).filter(|copied| Some(copied) != self.value.as_ref());
        let stands = div().children(self.value.clone().map(&drawn));
        let value = match copied {
            Some(copied) => {
                let copied = div().child(crate::a11y::said_otherwise(drawn(copied)));
                done_for_a_moment(&answered.mark, copied, stands)
            }
            None => stands,
        };
        let shrinks = value.flex_initial().min_w_0();
        div().id("value").min_w_0().child(shrinks)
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
