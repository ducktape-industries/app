//! The page's own words over the canvas while Ducktape opens (`www/index.html`, `#loading`): the document names the
//! steps up to this script's start, and from then on each is the app's (`FirstStep`), until the first screen a person is
//! on is drawn under them. A step's right slot turns until the next, since nobody knows how long one takes.
use crate::shell::Shell;
use ducktape_host::locale::Words;
use ducktape_host::session::{Derived, FirstStep, Shared, Slice};
use gpui_kit::{App, AppContext as _, Entity};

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

/// Whether the app's window shows its first picture, which the browser takes a while to draw once the window opened.
/// What is asked for at the next frame comes before that one is drawn, so the second is the first with a picture up.
pub(crate) fn window(cx: &mut App) -> Entity<Slice<bool>> {
    let shows = cx.new(|_| Slice::new(false));
    let opened = shows.clone();
    cx.observe_new(move |_: &mut gpui_kit::component::Root, window, _| {
        let Some(window) = window else { return };
        let shows = opened.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| {
                shows.update(cx, |shows, cx| shows.set(true, cx));
            });
        });
    })
    .detach();
    shows
}

#[derive(PartialEq)]
enum Now {
    /// Before the app's first step is known, and until its window has something to show, what was said last goes on.
    Starts,
    At(FirstStep),
    Over,
}

/// Says each step of `app` until its first screen shows in `window`. `app` is none where the node it goes to may never
/// answer: the way to another is in the screens, so they stand from the window on.
pub(crate) fn follow(window: Entity<Slice<bool>>, app: Option<Shared>, shell: Shell, cx: &mut App) {
    let now = cx.new(|cx| {
        Derived::new(
            move |reads| {
                let step = app.as_ref().and_then(|app| FirstStep::of(app, reads));
                let opens_bare = |app| ducktape_phone::shell::opens_bare(app, reads);
                let is_bare = shell == Shell::Phone && app.as_ref().is_some_and(opens_bare);
                match (step, *reads.read(&window).get() && !is_bare) {
                    (Some(step), _) => Now::At(step),
                    (None, false) => Now::Starts,
                    (None, true) => Now::Over,
                }
            },
            cx,
        )
    });
    let told = now.clone();
    let tell = move |cx: &App| {
        let t = crate::page::tongue();
        match told.read(cx).get() {
            Now::Starts => {}
            Now::At(FirstStep::Connecting(host)) => says(&say!(t, connecting_to_host, host)),
            Now::At(FirstStep::SigningIn) => says(&say!(t, signing_in)),
            Now::Over => is_over(),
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
