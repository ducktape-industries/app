//! What the bar over an artifact says, and what its Copy code copies.
use super::ArtifactPane;
use crate::shell::entities::Derived;
use crate::shell::ink::Ink;
use crate::shell::layers::tests::{Seed, drawn, frame, named, open_console, press};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, px, size,
};

const LINK: &str = "duck://duckpond-725bcad1/files/shared/design/system.html";

struct Bar(Entity<ArtifactPane>);

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), false);
        self.0
            .update(cx, |pane, cx| pane.bar(LINK, &ink, window, cx))
    }
}

fn bar(cx: &mut TestAppContext) -> (Entity<ArtifactPane>, VisualTestContext) {
    let (app, console, _, _) = open_console(Seed::boot(), cx);
    let own = app
        .windows
        .read_with(cx, |windows, _| windows.own(console).cloned())
        .expect("the console's entities");
    let window = cx.open_window(size(px(720.), px(40.)), |window, cx| {
        let showing = cx.new(|cx| Derived::new(|_| None, cx));
        let (desk, dark) = (&own.desk, &own.dark);
        let pane =
            cx.new(|cx| ArtifactPane::new(&app, desk, &showing, dark, console, 0, window, cx));
        cx.observe(&pane, |_, _, cx| cx.notify()).detach();
        Bar(pane)
    });
    let pane = (window.read_with(cx, |bar, _| bar.0.clone())).expect("the bar's window");
    let mut native = VisualTestContext::from_window(window.into(), cx);
    frame(&mut native);
    (pane, native)
}

#[gpui_kit::test]
fn preview_and_code_are_written_on_their_buttons(cx: &mut TestAppContext) {
    let (_, mut native) = bar(cx);
    let written: Vec<String> = native.update(|window, _| {
        let words = window.painted_words().map(|(words, _)| words.to_string());
        words.collect()
    });
    for name in ["Preview", "Code"] {
        assert!(written.iter().any(|word| word == name), "{written:?}");
    }
}

#[gpui_kit::test]
fn the_code_is_copied_whole_once_it_is_read(cx: &mut TestAppContext) {
    const CODE: &str = "<!doctype html>\n<h1>Design system</h1>\n";
    let (pane, mut native) = bar(cx);
    let code = |read, native: &mut VisualTestContext| {
        pane.update(native, |pane, cx| {
            pane.code = Some((LINK.into(), read));
            cx.notify()
        });
        named(&drawn(native), "Copy code")
    };
    assert!(!code(None, &mut native), "it is still being read");
    assert!(code(Some(Ok(CODE.into())), &mut native));
    press("Copy code", &mut native);
    let copied = native.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(CODE));
    let shown = native.update(|window, _| window.drawn_as("done-for-a-moment").count());
    assert_eq!(shown, 1, "nothing shows that it was copied");
}
