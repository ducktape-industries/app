//! What the bar over an artifact says.
use super::ArtifactPane;
use crate::shell::entities::Derived;
use crate::shell::ink::Ink;
use crate::shell::layers::tests::{Seed, frame, open_console};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, px, size,
};

const LINK: &str = "duck://duckpond-725bcad1/files/shared/design/system.html";

struct Bar(Entity<ArtifactPane>);

impl Render for Bar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), false);
        self.0.update(cx, |pane, cx| pane.bar(LINK, &ink, cx))
    }
}

#[gpui_kit::test]
fn preview_and_code_are_written_on_their_buttons(cx: &mut TestAppContext) {
    let (app, console, _, _) = open_console(Seed::boot(), cx);
    let own = app
        .windows
        .read_with(cx, |windows, _| windows.own(console).cloned())
        .expect("the console's entities");
    let window = cx.open_window(size(px(720.), px(40.)), |window, cx| {
        let showing = cx.new(|cx| Derived::new(|_| None, cx));
        let (desk, dark) = (&own.desk, &own.dark);
        Bar(cx.new(|cx| ArtifactPane::new(&app, desk, &showing, dark, console, 0, window, cx)))
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    frame(&mut native);
    let written: Vec<String> = native.update(|window, _| {
        let words = window.painted_words().map(|(words, _)| words.to_string());
        words.collect()
    });
    for name in ["Preview", "Code"] {
        assert!(written.iter().any(|word| word == name), "{written:?}");
    }
}
