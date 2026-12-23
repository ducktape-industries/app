//! An artifact's page on its own, filling the pane it is drawn in: the desk's Artifact window, a CEF page with
//! feature `web`, else the shell's own frame (`contract::ArtifactFrames`, a browser's iframe) placed over the pane.

use super::*;

#[cfg(feature = "web")]
pub struct ArtifactPage {
    page: Entity<ducktape_web::Page>,
    _state: Subscription,
    _leave: Subscription,
    _follow: Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)>,
}

impl EventEmitter<Opened> for ArtifactPage {}

#[cfg(feature = "web")]
impl ArtifactPage {
    pub fn new(
        link: &str,
        network: &crate::runtime::Network,
        program: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        serve_the_network();
        follow_the_app(cx);
        let profile = profile_of(network, program);
        let page = cx.new(|cx| ducktape_web::Page::new(link, profile, window, cx));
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
        self.page.update(cx, |page, cx| page.set_hidden(hidden, cx));
    }
}

#[cfg(feature = "web")]
impl Render for ArtifactPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        follow_the_app(cx);
        let every_window = crate::session::text_scale(None, cx).unwrap_or(1.);
        let shown = self.page.read(cx);
        shown.follow_app_zoom(f64::from(every_window));
        match shows_its_page(shown.unavailable(), shown.state()) {
            true => div()
                .size_full()
                .bg(ground(cx))
                .child(unconfined::beside(self.page.clone(), cx)),
            false => unopened(cx),
        }
    }
}

#[cfg(not(feature = "web"))]
pub struct ArtifactPage {
    frame: Option<std::rc::Rc<dyn crate::contract::ArtifactFrame>>,
    hidden: std::rc::Rc<std::cell::Cell<bool>>,
    _follow: Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)>,
}

#[cfg(not(feature = "web"))]
impl ArtifactPage {
    pub fn new(
        link: &str,
        _: &crate::runtime::Network,
        _: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let frame: Option<std::rc::Rc<dyn crate::contract::ArtifactFrame>> = crate::contract::os()
            .artifact_frames()
            .map(|frames| frames.open(link).into());
        let follow = frame.clone().and_then(|frame| {
            use futures::StreamExt as _;
            let (following, mut changed) = crate::runtime::artifact::follow(link)?;
            let reloads = cx.spawn(async move |_, _| {
                while changed.next().await.is_some() {
                    frame.reload();
                }
            });
            Some((following, reloads))
        });
        Self {
            frame,
            hidden: Default::default(),
            _follow: follow,
        }
    }

    pub fn set_hidden(&self, hidden: bool, _: &mut gpui_kit::App) {
        self.hidden.set(hidden);
        if let (true, Some(frame)) = (hidden, &self.frame) {
            frame.place(None);
        }
    }
}

#[cfg(not(feature = "web"))]
impl Render for ArtifactPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = self.frame.clone() else {
            return unopened(cx);
        };
        let hidden = self.hidden.clone();
        let places = gpui_kit::canvas(
            move |bounds, _, _| {
                let shown = [
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ];
                frame.place((!hidden.get()).then_some(shown));
            },
            |_, _, _, _| {},
        )
        .size_full();
        div().size_full().bg(ground(cx)).child(places)
    }
}

fn unopened(cx: &App) -> gpui_kit::Div {
    let muted = crate::theme::hsla(crate::theme::palette(cx).muted);
    div()
        .size_full()
        .bg(ground(cx))
        .flex()
        .items_center()
        .justify_center()
        .text_color(muted)
        .child(crate::locale::says(
            cx,
            "This page could not be opened.",
            "이 페이지를 열 수 없습니다.",
        ))
}
