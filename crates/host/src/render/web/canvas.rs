//! An artifact's page on its own, filling the pane it is drawn in: the desk's canvas.

use super::*;

pub struct CanvasPage {
    page: Entity<ducktape_web::Page>,
    _state: Subscription,
    _leave: Subscription,
    _zoomed: Subscription,
    _follow: Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)>,
}

impl EventEmitter<Opened> for CanvasPage {}

impl CanvasPage {
    pub fn new(link: &str, program: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        serve_the_network();
        ducktape_web::color_scheme(gpui_kit::component::Theme::global(cx).is_dark());
        let page = cx.new(|cx| ducktape_web::Page::new(link, profile_of(program), window, cx));
        let state = cx.subscribe(&page, |_, _, _: &ducktape_web::PageState, cx| cx.notify());
        let leave = cx.subscribe(&page, |_, _, leave: &ducktape_web::Leave, cx| {
            cx.emit(Opened(leave.0.clone()))
        });
        let zoomed = cx.subscribe(&page, |_, _, _: &ducktape_web::Zoomed, cx| cx.notify());
        let follow = reloading(link, &page, cx);
        Self {
            page,
            _state: state,
            _leave: leave,
            _zoomed: zoomed,
            _follow: follow,
        }
    }
}

fn zoom_bar(zoom: f64, page: &Entity<ducktape_web::Page>, cx: &mut Context<CanvasPage>) -> Div {
    let palette = crate::theme::palette(cx);
    let muted = crate::theme::hsla(palette.muted);
    let raised = crate::theme::hsla(palette.surface_raised);
    let border = crate::theme::hsla(palette.border);
    let ink = crate::a11y::ink(cx);
    let hit = px(design::height::HIT as f32);
    let control = |id: &'static str, label: &'static str, shown: String, change| {
        let page = page.clone();
        let button = div()
            .id(id)
            .control(gpui_kit::Role::Button, label)
            .min_w(hit)
            .min_h(hit)
            .px(px(design::spacing::XXS as f32))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(muted)
            .hover(move |style| style.bg(raised))
            .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
                page.update(cx, |page, cx| page.zoom(change, cx));
            })
            .child(shown);
        crate::a11y::keyboard(button, ink)
    };
    let percent = format!("{}%", (zoom * 100.).round());
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_end()
        .gap(px(design::spacing::XXS as f32))
        .px(px(design::spacing::SM as f32))
        .border_b_1()
        .border_color(border)
        .child(control(
            "canvas-zoom-out",
            "Zoom out",
            "−".into(),
            ducktape_web::Zoom::Out,
        ))
        .child(control(
            "canvas-zoom-reset",
            "Zoom to 100%",
            percent,
            ducktape_web::Zoom::Reset,
        ))
        .child(control(
            "canvas-zoom-in",
            "Zoom in",
            "+".into(),
            ducktape_web::Zoom::In,
        ))
}

impl Render for CanvasPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ducktape_web::color_scheme(gpui_kit::component::Theme::global(cx).is_dark());
        let shown = self.page.read(cx);
        let shows = shows_its_page(shown.unavailable(), shown.state());
        let zoom = shown.zoom_factor();
        let muted = crate::theme::hsla(crate::theme::palette(cx).muted);
        let pane = div().size_full().bg(ground(cx));
        match shows {
            true => pane
                .flex()
                .flex_col()
                .child(zoom_bar(zoom, &self.page, cx))
                .child(div().flex_1().min_h_0().child(self.page.clone())),
            false => pane
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child("This page could not be opened."),
        }
    }
}
