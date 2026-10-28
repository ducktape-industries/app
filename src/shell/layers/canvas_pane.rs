//! An artifact opened as a canvas, in a pane: the page its pane shows
//! (`Pane::showing`), filling it (`render::web::CanvasPage`).

use super::super::WindowKey;
use super::super::entities::{Desk, Entities};
use gpui_kit::{
    Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window,
    div,
};
#[cfg(feature = "web")]
use {super::super::entities::Windows, gpui_kit::AppContext as _};

pub(in crate::shell) struct CanvasPane {
    key: WindowKey,
    instance: u64,
    desk: Entity<Desk>,
    #[cfg(feature = "web")]
    windows: Entity<Windows>,
    #[cfg(feature = "web")]
    page: Option<(
        String,
        Entity<ducktape_host::render::web::CanvasPage>,
        Subscription,
    )>,
    _observing: Subscription,
}

impl CanvasPane {
    pub(in crate::shell) fn new(
        app: &Entities,
        desk: &Entity<Desk>,
        key: WindowKey,
        instance: u64,
        cx: &mut Context<Self>,
    ) -> Self {
        let _ = app;
        Self {
            key,
            instance,
            desk: desk.clone(),
            #[cfg(feature = "web")]
            windows: app.windows.clone(),
            #[cfg(feature = "web")]
            page: None,
            _observing: cx.observe(desk, |_, _, cx| cx.notify()),
        }
    }

    fn showing(&self, cx: &Context<Self>) -> Option<String> {
        self.desk
            .read(cx)
            .get()
            .panes
            .iter()
            .find(|pane| pane.instance == self.instance)
            .and_then(|pane| pane.showing.clone())
    }
}

fn quiet(words: &str) -> gpui_kit::AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(words.to_owned())
        .into_any_element()
}

impl Render for CanvasPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.canvas", 1);
        let Some(link) = self.showing(cx) else {
            return quiet("Nothing is open on the canvas.");
        };
        #[cfg(feature = "web")]
        {
            let holds_this_link = self.page.as_ref().is_some_and(|(held, _, _)| *held == link);
            if !holds_this_link {
                let page = cx.new(|cx| {
                    ducktape_host::render::web::CanvasPage::new(
                        &link,
                        crate::ui::layout::CANVAS,
                        window,
                        cx,
                    )
                });
                let windows = self.windows.clone();
                let left = cx.subscribe(
                    &page,
                    move |_, _, opened: &ducktape_host::render::web::Opened, cx| {
                        windows.update(cx, |windows, cx| windows.open_link(&opened.0, None, cx));
                    },
                );
                self.page = Some((link.clone(), page, left));
            }
            if let Some((_, page, _)) = &self.page {
                return div().size_full().child(page.clone()).into_any_element();
            }
        }
        let _ = window;
        quiet(&link)
    }
}
