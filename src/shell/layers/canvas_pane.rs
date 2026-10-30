//! An artifact opened as a canvas, in a pane: the page its pane shows (`Pane::showing`), filling
//! it (`render::web::CanvasPage`), with the files beside it (`explorer`) and, over it, its path
//! and Preview / Code.

mod explorer;
#[cfg(test)]
mod explorer_tests;

use super::super::WindowKey;
use super::super::entities::{Desk, Entities, Prefs, Slice, Windows};
use super::super::ink::{Ink, mono, sans};
use super::fields::{NativeInput, TextField};
use crate::a11y::Control as _;
use ducktape_host::runtime::artifact;
use explorer::{Ask, Explorer, Row};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Clone)]
enum Press {
    Page(String),
    Other(String),
    Folder(String),
    More(String),
    Retry(String),
}

pub(in crate::shell) struct CanvasPane {
    key: WindowKey,
    instance: u64,
    desk: Entity<Desk>,
    windows: Entity<Windows>,
    prefs: Entity<Slice<Prefs>>,
    explorer: Explorer,
    shown: Option<String>,
    files_shown: bool,
    code: Option<(String, Option<Result<String, String>>)>,
    find: Option<NativeInput>,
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
        let mut pane = Self {
            key,
            instance,
            desk: desk.clone(),
            windows: app.windows.clone(),
            prefs: app.prefs.clone(),
            explorer: Explorer::default(),
            shown: None,
            files_shown: true,
            code: None,
            find: None,
            #[cfg(feature = "web")]
            page: None,
            _observing: cx.observe(desk, |pane, _, cx| {
                pane.follow_showing(cx);
                pane.tell_page(cx);
                cx.notify();
            }),
        };
        pane.follow_showing(cx);
        pane
    }

    fn showing(&self, cx: &App) -> Option<String> {
        self.desk
            .read(cx)
            .get()
            .panes
            .iter()
            .find(|pane| pane.instance == self.instance)
            .and_then(|pane| pane.showing.clone())
    }

    fn follow_showing(&mut self, cx: &mut Context<Self>) {
        let showing = self.showing(cx);
        if showing == self.shown {
            return;
        }
        self.shown = showing.clone();
        let Some(link) = showing else {
            return;
        };
        for ask in self.explorer.showed(&link, artifact::folder(&link)) {
            self.list(ask, cx);
        }
        if self.code.is_some() {
            self.read_code(link, cx);
        }
    }

    fn list(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let (sent, heard) = futures::channel::oneshot::channel();
        artifact::spawn_list(ask.folder.clone(), ask.after.clone(), move |answer| {
            let _ = sent.send(answer);
        });
        cx.spawn(async move |pane, cx| {
            let answer = heard
                .await
                .unwrap_or_else(|_| Err("the listing was dropped".to_owned()));
            let _ = pane.update(cx, |pane, cx| {
                pane.explorer.answered(&ask, answer);
                cx.notify();
            });
        })
        .detach();
    }

    fn read_code(&mut self, link: String, cx: &mut Context<Self>) {
        self.code = Some((link.clone(), None));
        let (sent, heard) = futures::channel::oneshot::channel();
        artifact::spawn_read(link.clone(), move |read| {
            let text = String::from_utf8_lossy(&read.body).into_owned();
            let _ = sent.send(match read.status {
                200 => Ok(text),
                _ => Err(text),
            });
        });
        cx.spawn(async move |pane, cx| {
            let text = heard
                .await
                .unwrap_or_else(|_| Err("the read was dropped".to_owned()));
            let _ = pane.update(cx, |pane, cx| {
                let still_this_page = pane.code.as_ref().is_some_and(|(asked, _)| *asked == link);
                if still_this_page {
                    pane.code = Some((link, Some(text)));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn show_code(&mut self, code: bool, cx: &mut Context<Self>) {
        match (code, self.shown.clone()) {
            (true, Some(link)) => self.read_code(link, cx),
            _ => self.code = None,
        }
        self.tell_page(cx);
        cx.notify();
    }

    fn pressed(&mut self, press: &Press, cx: &mut Context<Self>) {
        let ask = match press {
            Press::Page(link) => {
                let instance = self.instance;
                let link = link.clone();
                self.desk
                    .update(cx, |desk, cx| desk.set_showing(instance, link, cx));
                None
            }
            Press::Other(link) => {
                self.windows
                    .update(cx, |windows, cx| windows.open_link(link, None, cx));
                None
            }
            Press::Folder(folder) => self.explorer.toggle(folder),
            Press::More(folder) => self.explorer.more(folder),
            Press::Retry(folder) => self.explorer.retry(folder),
        };
        if let Some(ask) = ask {
            self.list(ask, cx);
        }
        cx.notify();
    }

    fn row(&self, row: Row, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::assets::IconName;
        let line = |depth: usize| {
            sans(400, 13.)
                .h(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(12. + 16. * depth as f32))
                .pr(px(8.))
                .text_color(ink.ink)
        };
        let (id, name, depth, glyph, current, press) = match row {
            Row::Head(words) => {
                return mono(500, 11.)
                    .px(px(12.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .text_color(ink.muted)
                    .truncate()
                    .child(words)
                    .into_any_element();
            }
            Row::Asking { depth } => {
                return line(depth)
                    .text_color(ink.muted)
                    .child("Reading…")
                    .into_any_element();
            }
            Row::Failed {
                folder,
                words,
                depth,
            } => (
                format!("failed/{folder}"),
                format!("{words} · Try again"),
                depth,
                IconName::Folder,
                false,
                Press::Retry(folder),
            ),
            Row::Opened {
                link,
                name,
                current,
            } => (
                format!("opened/{link}"),
                name,
                0,
                IconName::FileText,
                current,
                Press::Page(link),
            ),
            Row::Folder {
                link,
                name,
                depth,
                open,
            } => (
                format!("folder/{link}"),
                name,
                depth,
                match open {
                    true => IconName::FolderOpen,
                    false => IconName::Folder,
                },
                false,
                Press::Folder(link),
            ),
            Row::File {
                link,
                name,
                depth,
                current,
            } => {
                let press = match explorer::is_page(&link) {
                    true => Press::Page(link.clone()),
                    false => Press::Other(link.clone()),
                };
                (
                    format!("file/{link}"),
                    name,
                    depth,
                    IconName::FileText,
                    current,
                    press,
                )
            }
            Row::More { folder, depth } => (
                format!("more/{folder}"),
                "More".to_owned(),
                depth,
                IconName::ChevronDown,
                false,
                Press::More(folder),
            ),
        };
        let (hover, raised) = (ink.surface, ink.raised);
        crate::a11y::keyboard(
            line(depth)
                .id(SharedString::from(format!("canvas-files/{id}")))
                .control(Role::Button, name.clone())
                .cursor_pointer()
                .when(current, |row| row.bg(raised).font_weight(FontWeight(500.)))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |pane, _, _, cx| pane.pressed(&press, cx)))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(ink.muted)
                        .child(gpui_kit::component::Icon::new(glyph).size(px(14.))),
                )
                .child(div().flex_1().min_w_0().truncate().child(name)),
            ink.ink,
        )
        .into_any_element()
    }

    fn files(&mut self, ink: &Ink, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.find.is_none() {
            self.find = Some(NativeInput::new(
                "Find a page",
                false,
                |pane: &mut Self, text, cx| {
                    pane.explorer.find(text);
                    cx.notify();
                },
                |_, _| {},
                window,
                cx,
            ));
        }
        let find = self.find.as_ref().map(|find| {
            find.input(
                "canvas-files-find",
                TextField {
                    label: "Find a page".into(),
                    private: false,
                    error: None,
                    size: 13.,
                },
                cx,
            )
        });
        let rows: Vec<AnyElement> = self
            .explorer
            .rows(self.shown.as_deref())
            .into_iter()
            .map(|row| self.row(row, ink, cx))
            .collect();
        div()
            .w(px(248.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(ink.line)
            .bg(ink.surface)
            .child(div().p(px(8.)).children(find))
            .child(
                div()
                    .id("canvas-files-tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pb(px(8.))
                    .children(rows),
            )
            .into_any_element()
    }

    fn bar_button(
        &self,
        id: &'static str,
        name: &'static str,
        chosen: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
        press: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let hover = ink.surface;
        crate::a11y::keyboard(
            sans(if chosen { 500 } else { 400 }, 13.)
                .id(id)
                .control(Role::Button, name)
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_color(match chosen {
                    true => ink.ink,
                    false => ink.muted,
                })
                .when(chosen, |button| button.bg(ink.raised))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |pane, _, _, cx| press(pane, cx))),
            ink.ink,
        )
    }

    fn bar(&self, link: &str, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::assets::IconName;
        let code = self.code.is_some();
        let hover = ink.surface;
        let files = crate::a11y::keyboard(
            div()
                .id("canvas-files-shown")
                .control(
                    Role::Button,
                    match self.files_shown {
                        true => "Hide files",
                        false => "Show files",
                    },
                )
                .aria_toggled(self.files_shown.into())
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(ink.muted)
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(|pane, _, _, cx| {
                    pane.files_shown = !pane.files_shown;
                    cx.notify();
                }))
                .child(gpui_kit::component::Icon::new(IconName::PanelLeft).size(px(16.))),
            ink.ink,
        );
        div()
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .border_b_1()
            .border_color(ink.line)
            .child(files)
            .child(
                mono(400, 12.)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.muted)
                    .child(explorer::path_of(link)),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .border_1()
                    .border_color(ink.strong)
                    .child(self.bar_button(
                        "canvas-preview",
                        "Preview",
                        !code,
                        ink,
                        cx,
                        |pane, cx| pane.show_code(false, cx),
                    ))
                    .child(
                        self.bar_button("canvas-code", "Code", code, ink, cx, |pane, cx| {
                            pane.show_code(true, cx)
                        }),
                    ),
            )
            .into_any_element()
    }

    fn code(&self, ink: &Ink) -> Option<AnyElement> {
        let (_, read) = self.code.as_ref()?;
        let (text, color) = match read {
            None => ("Reading…".to_owned(), ink.muted),
            Some(Ok(text)) => (text.clone(), ink.ink),
            Some(Err(words)) => (words.clone(), ink.muted),
        };
        Some(
            div()
                .id("canvas-code-text")
                .size_full()
                .overflow_scroll()
                .p(px(16.))
                .bg(ink.bg)
                .child(mono(400, 12.).text_color(color).child(text))
                .into_any_element(),
        )
    }

    #[cfg(feature = "web")]
    fn page(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let holds_this_link = self.page.as_ref().is_some_and(|(held, _, _)| held == link);
        if !holds_this_link {
            let page = cx.new(|cx| {
                ducktape_host::render::web::CanvasPage::new(
                    link,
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
            self.page = Some((link.to_owned(), page, left));
            self.tell_page(cx);
        }
        match &self.page {
            Some((_, page, _)) => div().size_full().child(page.clone()).into_any_element(),
            None => quiet(link),
        }
    }

    fn tell_page(&self, cx: &mut App) {
        #[cfg(feature = "web")]
        if let Some((_, page, _)) = &self.page {
            let hidden = self.code.is_some() || self.covered(cx);
            page.update(cx, |page, cx| page.set_hidden(hidden, cx));
        }
        let _ = cx;
    }

    #[cfg(feature = "web")]
    fn covered(&self, cx: &App) -> bool {
        let on_desk = self
            .windows
            .read(cx)
            .by_window()
            .get(&self.key)
            .is_some_and(|own| own.kind == crate::shell::WindowKind::Console);
        let layout = self.desk.read(cx).get();
        layout
            .panes
            .iter()
            .position(|pane| pane.instance == self.instance)
            .is_some_and(|index| layout.covered(index, on_desk))
    }

    #[cfg(not(feature = "web"))]
    fn page(&mut self, link: &str, _: &mut Window, _: &mut Context<Self>) -> AnyElement {
        quiet(link)
    }
}

fn quiet(words: &str) -> AnyElement {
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
        let Some(link) = self.shown.clone() else {
            return quiet("Nothing is open on the canvas.");
        };
        let ink = Ink::of(self.prefs.read(cx).get().dark());
        let files = self.files_shown.then(|| self.files(&ink, window, cx));
        let bar = self.bar(&link, &ink, cx);
        let body = match self.code(&ink) {
            Some(code) => code,
            None => self.page(&link, window, cx),
        };
        div()
            .size_full()
            .flex()
            .bg(ink.bg)
            .text_color(ink.ink)
            .children(files)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .child(div().flex_1().min_h_0().child(body)),
            )
            .into_any_element()
    }
}
