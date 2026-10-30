//! An artifact's page on its own, filling the pane it is drawn in: the desk's canvas.

use super::*;

pub struct CanvasPage {
    page: Entity<ducktape_web::Page>,
    _state: Subscription,
    _leave: Subscription,
    _follow: Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)>,
}

impl EventEmitter<Opened> for CanvasPage {}

impl CanvasPage {
    pub fn new(link: &str, program: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        serve_the_network();
        follow_the_app(cx);
        let page = cx.new(|cx| ducktape_web::Page::new(link, profile_of(program), window, cx));
        let state = cx.subscribe(&page, |_, _, _: &ducktape_web::PageState, cx| cx.notify());
        let leave = cx.subscribe(&page, |_, _, leave: &ducktape_web::Leave, cx| {
            cx.emit(Opened(leave.0.clone()))
        });
        let follow = reloading(link, &page, cx);
        Self {
            page,
            _state: state,
            _leave: leave,
            _follow: follow,
        }
    }

    pub fn set_hidden(&self, hidden: bool, cx: &mut gpui_kit::App) {
        self.page.update(cx, |page, _| page.set_hidden(hidden));
    }
}

impl Render for CanvasPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        follow_the_app(cx);
        let shown = self.page.read(cx);
        let shows = shows_its_page(shown.unavailable(), shown.state());
        let muted = crate::theme::hsla(crate::theme::palette(cx).muted);
        let pane = div().size_full().bg(ground(cx));
        match shows {
            true => pane.child(self.page.clone()),
            false => pane
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child("This page could not be opened."),
        }
    }
}
