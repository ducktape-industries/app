//! The page's own words over the canvas while Ducktape opens (`www/index.html`, `#loading`): the document names the
//! steps up to this script's start, `node::served` the first ask of a node, and from then on each is the app's
//! (`FirstStep`), until the first screen a person is on is drawn under them. A step's right slot turns until the next,
//! since nobody knows how long one takes.
use ducktape_host::locale::Words;
use ducktape_host::render::opens_covered;
use ducktape_host::session::{Derived, FirstStep, Shared, Slice};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity};

fn part(id: &str) -> Option<web_sys::Element> {
    crate::node::page().document()?.get_element_by_id(id)
}

pub(crate) fn is_over() {
    if let Some(loading) = part("loading") {
        loading.remove();
    }
}

pub(crate) fn says(words: &Words) {
    if let Some(step) = part("step") {
        step.set_text_content(Some(words));
    }
    if let Some(much) = part("much") {
        much.set_text_content(None);
    }
    if let Some(row) = part("now") {
        let _ = row.remove_attribute("style");
    }
}

/// The app's window, once it opened.
pub(crate) fn window(cx: &mut App) -> Entity<Slice<Option<AnyWindowHandle>>> {
    let window = cx.new(|_| Slice::new(None));
    let opened = window.clone();
    cx.observe_new(move |_: &mut gpui_kit::component::Root, window, cx| {
        let Some(window) = window else { return };
        let handle = window.window_handle();
        opened.update(cx, |opened, cx| opened.set(Some(handle), cx));
    })
    .detach();
    window
}

/// Takes the row away once `window` shows what it draws next. What is asked for at the next frame comes before that
/// one is drawn, so the second is the first with its picture up.
fn is_over_with_the_next_picture(window: AnyWindowHandle, cx: &mut App) {
    let _ = window.update(cx, |_, window, _| {
        window.on_next_frame(|window, _| window.on_next_frame(|_, _| is_over()));
    });
}

#[derive(Clone, PartialEq)]
enum Now {
    /// Before the app's first step is known, and until its window has something to show, what was said last goes on.
    Starts,
    At(FirstStep),
    Over(AnyWindowHandle),
}

/// Says each step of `app` until its first screen shows in `window`. `app` is none where the node it goes to may never
/// answer: the way to another is in the screens, so they stand from the window on.
pub(crate) fn follow(
    window: Entity<Slice<Option<AnyWindowHandle>>>,
    app: Option<Shared>,
    cx: &mut App,
) {
    let now = cx.new(|cx| {
        Derived::new(
            move |reads| {
                let app = app.as_ref();
                let step = app.and_then(|app| FirstStep::of(app, reads));
                let is_covered = app.is_some_and(|app| opens_covered(app, reads));
                match (step, *reads.read(&window).get()) {
                    (Some(step), _) => Now::At(step),
                    (None, Some(window)) if !is_covered => Now::Over(window),
                    (None, _) => Now::Starts,
                }
            },
            cx,
        )
    });
    let told = now.clone();
    let tell = move |cx: &mut App| {
        let t = crate::page::tongue();
        let now = told.read(cx).get().clone();
        match now {
            Now::Starts => {}
            Now::At(FirstStep::Connecting(host)) => says(&say!(t, connecting_to_host, host)),
            Now::At(FirstStep::SigningIn) => says(&say!(t, signing_in)),
            Now::Over(window) => is_over_with_the_next_picture(window, cx),
        }
    };
    tell(cx);
    cx.observe(&now, move |_, cx| tell(cx)).detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn a_step_takes_the_place_of_the_one_before_and_of_how_far_that_was() {
        let document = crate::node::page().document().expect("a document");
        let body = document.body().expect("a body");
        let loading = document.create_element("div").expect("an element");
        loading.set_id("loading");
        loading.set_inner_html(
            r#"<div id="now" style="--here: 40%"><span id="step">Downloading Ducktape</span><span id="much">40%</span></div>"#,
        );
        body.append_child(&loading).expect("the loading is drawn");
        let step = say!(crate::page::tongue(), signing_in);
        says(&step);
        assert_eq!(loading.text_content().as_deref(), Some(&*step));
        assert_eq!(part("now").and_then(|row| row.get_attribute("style")), None);
        is_over();
        assert!(part("loading").is_none());
        says(&step);
        is_over();
    }
}
