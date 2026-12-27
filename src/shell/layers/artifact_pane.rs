//! An artifact opened in the Artifact window, a pane of its own: the page its pane shows (`Pane::showing`), filling
//! it (`render::web::ArtifactPage`), with the files beside it (`explorer`) and, over it, its path
//! and Preview / Code, with Copy code while the code shows.

mod explorer;
#[cfg(test)]
mod explorer_tests;
#[cfg(test)]
mod tests;

use super::super::WindowKey;
use super::super::entities::{Derived, Desk, Entities, Net, Observed, Windows};
use super::super::ink::{self, Ink, mono, sans, spinner, words};
use super::fields::{NativeInput, TextField};
use crate::a11y::Control as _;
use ducktape_host::locale::{Phrase, Tongue, Words, phrase};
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

pub(in crate::shell) struct ArtifactPane {
    key: WindowKey,
    instance: u64,
    desk: Entity<Desk>,
    windows: Entity<Windows>,
    net: Option<Net>,
    showing: Observed<Derived<Option<String>>>,
    dark: Observed<Derived<bool>>,
    explorer: Explorer,
    files_shown: bool,
    code: Option<(String, Option<Result<String, Phrase>>)>,
    find: NativeInput,
    page: Option<(
        String,
        Entity<ducktape_host::render::web::ArtifactPage>,
        Subscription,
    )>,
    _observing: [Subscription; 2],
}

impl ArtifactPane {
    #[allow(clippy::too_many_arguments, reason = "one pane, its window")]
    pub(in crate::shell) fn new(
        app: &Entities,
        desk: &Entity<Desk>,
        showing: &Entity<Derived<Option<String>>>,
        dark: &Entity<Derived<bool>>,
        key: WindowKey,
        instance: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = Tongue::of(cx);
        let find = NativeInput::new(
            t.says("Find a page", "페이지 찾기"),
            false,
            |pane: &mut Self, text, cx| {
                pane.explorer.find(text);
                cx.notify();
            },
            |_, _| {},
            window,
            cx,
        );
        let mut pane = Self {
            key,
            instance,
            desk: desk.clone(),
            windows: app.windows.clone(),
            net: app.windows.read(cx).net_of(key),
            showing: Observed::new(showing, cx),
            dark: Observed::new(dark, cx),
            explorer: Explorer::default(),
            files_shown: true,
            code: None,
            find,
            page: None,
            _observing: [
                cx.observe_in(showing, window, |pane, _, window, cx| {
                    pane.follow_showing(cx);
                    pane.page_follows(window, cx);
                }),
                cx.observe_in(desk, window, |pane, _, window, cx| {
                    pane.page_follows(window, cx)
                }),
            ],
        };
        pane.follow_showing(cx);
        pane.page_follows(window, cx);
        pane
    }

    fn shown(&self, cx: &App) -> Option<String> {
        self.showing.read(cx).get().clone()
    }

    fn follow_showing(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.shown(cx) else {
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
            let answer = heard.await.unwrap_or_else(|_| Err(ended()));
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
                _ => Err(Phrase::as_is(text)),
            });
        });
        cx.spawn(async move |pane, cx| {
            let text = heard.await.unwrap_or_else(|_| Err(ended()));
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

    fn show_code(&mut self, code: bool, window: &mut Window, cx: &mut Context<Self>) {
        match (code, self.shown(cx)) {
            (true, Some(link)) => self.read_code(link, cx),
            _ => self.code = None,
        }
        self.page_follows(window, cx);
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
                if let Some(net) = &self.net {
                    (self.windows).update(cx, |windows, cx| windows.open_link(net, link, None, cx));
                }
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
        let t = Tongue::of(cx);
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
            Row::Head(said) => {
                let head = mono(500, 11.)
                    .id(SharedString::from(format!("artifact-tree/{said}")))
                    .px(px(12.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .text_color(ink.muted)
                    .truncate();
                return crate::a11y::heading(head, 2, said).into_any_element();
            }
            Row::Asking { folder, depth } => {
                let id = |part: &str| SharedString::from(format!("artifact-tree/{part}/{folder}"));
                return line(depth)
                    .text_color(ink.muted)
                    .child(ink::status(id("reading"), t.says("Reading", "읽는 중")))
                    .child(spinner(id("spinner"), ink.muted))
                    .into_any_element();
            }
            Row::Missed(said) => {
                return ink::note("artifact-tree/missed", said, ink.muted)
                    .px(px(12.))
                    .py(px(6.))
                    .into_any_element();
            }
            Row::Failed {
                folder,
                words,
                depth,
            } => (
                format!("failed/{folder}"),
                Words::as_is(format!(
                    "{} · {}",
                    words.of(t),
                    t.says("Try again", "다시 시도")
                )),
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
                Words::as_is(name),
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
                Words::as_is(name),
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
                    Words::as_is(name),
                    depth,
                    IconName::FileText,
                    current,
                    press,
                )
            }
            Row::More { folder, depth } => (
                format!("more/{folder}"),
                t.says("More", "더 보기"),
                depth,
                IconName::ChevronDown,
                false,
                Press::More(folder),
            ),
        };
        let (hover, raised) = (ink.surface, ink.raised);
        crate::a11y::keyboard(
            line(depth)
                .id(SharedString::from(format!("artifact-files/{id}")))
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

    fn files(&mut self, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let t = Tongue::of(cx);
        let find = self.find.input(
            "artifact-files-find",
            TextField {
                label: t.says("Find a page", "페이지 찾기"),
                hint: None,
                private: false,
                error: None,
                size: 13.,
            },
            cx,
        );
        let shown = self.shown(cx);
        let rows: Vec<AnyElement> = self
            .explorer
            .rows(shown.as_deref(), Tongue::of(cx))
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
            .child(div().p(px(8.)).child(find))
            .child(
                crate::a11y::scrolls(
                    div()
                        .id("artifact-files-tree")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .pb(px(8.)),
                    Role::Group,
                    t.says("Files", "파일"),
                    ink.ink,
                )
                .children(rows),
            )
            .into_any_element()
    }

    fn bar_control(
        &self,
        id: &'static str,
        name: Words,
        ink: &Ink,
        cx: &mut Context<Self>,
        press: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let hover = ink.surface;
        crate::a11y::keyboard(
            sans(500, 13.)
                .id(id)
                .control(Role::Button, name)
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_color(ink.ink)
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |pane, _, window, cx| press(pane, window, cx))),
            ink.ink,
        )
    }

    fn bar_button(
        &self,
        id: &'static str,
        name: Words,
        chosen: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
        press: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let button = self.bar_control(id, name.clone(), ink, cx, press);
        match chosen {
            true => button.bg(ink.raised),
            false => button.font_weight(FontWeight(400.)).text_color(ink.muted),
        }
        .child(name)
    }

    /// Copies the code shown whole; none while there is none to copy.
    fn copy_code(&self, ink: &Ink, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let Some((link, Some(Ok(_)))) = &self.code else {
            return None;
        };
        let copies = ink::Copies::of(&link.clone().into(), window, cx);
        let label = Tongue::of(cx).says("Copy code", "코드 복사");
        let said = copies.word_over(label.clone(), ink.danger, cx);
        let copy = move |pane: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some((_, Some(Ok(text)))) = &pane.code {
                crate::shell::spoken::copy(&copies, text.clone(), cx)
            }
        };
        let button = self.bar_control("artifact-copy-code", label, ink, cx, copy);
        let edged = div().flex_none().border_1().border_color(ink.ink);
        Some(edged.child(button.child(said)))
    }

    fn bar(
        &self,
        link: &str,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        use gpui_kit::assets::IconName;
        let code = self.code.is_some();
        let hover = ink.surface;
        let files = crate::a11y::keyboard(
            div()
                .id("artifact-files-shown")
                .control(
                    Role::Button,
                    match self.files_shown {
                        true => t.says("Hide files", "파일 숨기기"),
                        false => t.says("Show files", "파일 보기"),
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
                    .flex()
                    .text_color(ink.muted)
                    .child(ink::copyable(
                        "artifact-path",
                        Words::as_is(explorer::path_of(link)),
                        explorer::path_of(link),
                        ink,
                    )),
            )
            .children(self.copy_code(ink, window, cx))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .border_1()
                    .border_color(ink.strong)
                    .child(self.bar_button(
                        "artifact-preview",
                        t.says("Preview", "미리보기"),
                        !code,
                        ink,
                        cx,
                        |pane, window, cx| pane.show_code(false, window, cx),
                    ))
                    .child(self.bar_button(
                        "artifact-code",
                        t.says("Code", "코드"),
                        code,
                        ink,
                        cx,
                        |pane, window, cx| pane.show_code(true, window, cx),
                    )),
            )
            .into_any_element()
    }

    fn code(&self, ink: &Ink, t: Tongue, cx: &Context<Self>) -> Option<AnyElement> {
        let (_, read) = self.code.as_ref()?;
        let failed = matches!(read, Some(Err(_)));
        let again = failed.then(|| {
            let pane = cx.weak_entity();
            let read_again = move |cx: &mut App| {
                let _ = pane.update(cx, |pane, cx| {
                    if let Some(link) = pane.shown(cx) {
                        pane.read_code(link, cx);
                        cx.notify();
                    }
                });
            };
            let again = t.says("Try again", "다시 시도");
            let (id, kind) = ("artifact-code-again", ink::Kind::Small);
            let again = ink::button(id, again, kind, read_again, ink::Press::Ready, ink);
            div().flex().pt(px(12.)).child(again)
        });
        let (text, color) = match read {
            None => (t.says("Reading", "읽는 중"), ink.muted),
            Some(Ok(text)) => (Words::as_is(text.clone()), ink.ink),
            Some(Err(words)) => (words.of(t).clone(), ink.muted),
        };
        let page = div()
            .id("artifact-code-text")
            .size_full()
            .overflow_scroll()
            .p(px(16.))
            .bg(ink.bg);
        Some(
            crate::a11y::scrolls(page, Role::Document, t.says("Code", "코드"), ink.ink)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            mono(400, 12.)
                                .text_color(color)
                                .child(words("artifact-code/said", text)),
                        )
                        .when(read.is_none(), |line| {
                            line.child(spinner("artifact-code-reading", ink.muted))
                        }),
                )
                .children(again)
                .into_any_element(),
        )
    }

    fn page(&self, link: &str) -> AnyElement {
        match &self.page {
            Some((held, page, _)) if held == link => {
                div().size_full().child(page.clone()).into_any_element()
            }
            _ => quiet(Words::as_is(link.to_owned())),
        }
    }

    /// The page is opened where the pane first shows it, never while it is covered or its code is read.
    fn page_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hidden = self.code.is_some() || self.covered(cx);
        let held = self.page.as_ref().map(|(held, _, _)| held.as_str());
        let asked = (self.shown(cx)).filter(|link| !hidden && held != Some(link.as_str()));
        if let Some((link, net)) = asked.zip(self.net.clone()) {
            self.open_page(link, net, window, cx);
        }
        if let Some((_, page, _)) = &self.page {
            page.update(cx, |page, cx| page.set_hidden(hidden, cx));
        }
    }

    fn open_page(&mut self, link: String, net: Net, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.new(|cx| {
            ducktape_host::render::web::ArtifactPage::new(
                &link,
                &net.network,
                crate::ui::layout::Content::Artifact.word(),
                window,
                cx,
            )
        });
        let windows = self.windows.clone();
        let left = cx.subscribe(
            &page,
            move |_, _, opened: &ducktape_host::render::web::Opened, cx| {
                windows.update(cx, |windows, cx| {
                    windows.open_link(&net, &opened.0, None, cx)
                });
            },
        );
        self.page = Some((link, page, left));
        cx.notify();
    }

    fn covered(&self, cx: &App) -> bool {
        let layout = self.desk.read(cx).get();
        layout
            .panes
            .iter()
            .position(|pane| pane.instance == self.instance)
            .is_some_and(|index| layout.covered(index))
    }
}

fn quiet(said: Words) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(words("artifact-quiet", said))
        .into_any_element()
}

fn ended() -> Phrase {
    phrase(
        "The app stopped before the answer came.",
        "답이 오기 전에 앱이 멈췄습니다.",
    )
}

impl Render for ArtifactPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tongue::of(cx);
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.artifact", 1);
        let Some(link) = self.shown(cx) else {
            return quiet(t.says("No artifact is open.", "열린 아티팩트가 없습니다."));
        };
        let ink = Ink::of(ducktape_host::theme::chosen(cx), *self.dark.read(cx).get());
        let files = self.files_shown.then(|| self.files(&ink, cx));
        let bar = self.bar(&link, &ink, window, cx);
        let body = match self.code(&ink, t, cx) {
            Some(code) => code,
            None => self.page(&link),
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
