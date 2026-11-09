//! The network drawer: Home's swipe to the right pulls it in from the left
//! edge over Home, a row for each network this phone has reached.

use super::look::{self, Palette};
use super::stack::Tab;
use super::{PAGER, Page, Paging, Root, swipe};
use ducktape_host::a11y::Control as _;
use ducktape_host::backend::RecentEndpoint;
use ducktape_host::motion::{self, Tween};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Edges, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, svg,
};

const SHARE_OF_WIDTH: f32 = 0.82;

const MARK: f32 = 36.;

/// The drawer over Home, by how open it is: 0 shut, 1 open.
#[derive(Clone, Copy, Debug)]
pub enum Drawer {
    /// Under the finger, `from` open where the finger caught it.
    Held { from: f32 },
    /// Let go, settling open or shut.
    Settling { tween: Tween, open: bool },
    /// Open, at rest.
    Open,
}

impl Root {
    fn networks_width(&self) -> f32 {
        (self.width * SHARE_OF_WIDTH).max(1.)
    }

    pub(super) fn pulls_networks(&self, cx: &App) -> bool {
        let at_the_bars_left_end = self.stack.read(cx).tab().beside(false).is_none();
        let rightward = self.along().is_some_and(|along| along > 0.);
        at_the_bars_left_end && rightward
    }

    pub(super) fn hold_networks(&mut self) {
        let caught = match self.paging {
            Some(Paging::Held { from }) => from,
            _ => 0.,
        };
        self.paging = None;
        let from = caught * self.width / self.networks_width();
        self.drawer = Some(Drawer::Held { from });
    }

    fn networks_held_open(&self, from: f32) -> f32 {
        let travel = self.swipe.map_or(0., |(x, _)| x);
        (from + travel / self.networks_width()).clamp(0., 1.)
    }

    fn networks_open_now(&self, cx: &App) -> f32 {
        match self.drawer {
            None => 0.,
            Some(Drawer::Held { from }) => self.networks_held_open(from),
            Some(Drawer::Settling { tween, .. }) => tween.at(motion::now(cx)).clamp(0., 1.),
            Some(Drawer::Open) => 1.,
        }
    }

    pub(super) fn drag_networks(&mut self, x: f32, speed: f32, cx: &mut Context<Self>) {
        if !matches!(self.drawer, Some(Drawer::Held { .. })) {
            let from = self.networks_open_now(cx);
            self.drawer = Some(Drawer::Held { from });
        }
        self.swipe = Some((x, speed));
        cx.notify();
    }

    pub(super) fn networks_let_go(&mut self, goes: bool, cx: &mut Context<Self>) {
        let Some(Drawer::Held { from }) = self.drawer else {
            return;
        };
        let open = self.networks_held_open(from);
        let speed = self.swipe.take().map_or(0., |(_, speed)| speed);
        let width = self.networks_width();
        let stays_open = match goes {
            true => swipe::crosses(open * width, speed, width),
            false => from > 0.5,
        };
        self.settle_networks(open, stays_open, speed / width, cx);
    }

    pub(super) fn shut_networks(&mut self, cx: &mut Context<Self>) {
        if self.drawer.is_none() {
            return;
        }
        let open = self.networks_open_now(cx);
        self.swipe = None;
        self.settle_networks(open, false, 0., cx);
    }

    fn settle_networks(&mut self, from: f32, open: bool, velocity: f32, cx: &mut Context<Self>) {
        let to = match open {
            true => 1.,
            false => 0.,
        };
        let tween = Tween::thrown(from, to, velocity, PAGER, cx);
        self.drawer = Some(Drawer::Settling { tween, open });
        cx.notify();
    }

    pub(super) fn networks_settled(&mut self, cx: &App) {
        let now = motion::now(cx);
        self.drawer = match self.drawer {
            Some(Drawer::Settling { tween, open }) if tween.done(now) => {
                open.then_some(Drawer::Open)
            }
            drawer => drawer,
        };
    }

    pub(super) fn networks_drawn(&mut self, page: Page, window: &Window, cx: &App) -> Option<f32> {
        if page != Page::Root(Tab::Home) {
            self.drawer = None;
        }
        let open = match self.drawer? {
            Drawer::Held { from } => self.networks_held_open(from),
            Drawer::Settling { tween, .. } => tween.frame(window, cx),
            Drawer::Open => 1.,
        };
        Some(open.clamp(0., 1.))
    }

    pub(super) fn networks_shifted(
        &self,
        layer: Stateful<Div>,
        open: Option<f32>,
    ) -> Stateful<Div> {
        let Some(open) = open else {
            return layer;
        };
        let by = open * self.networks_width();
        layer.left(px(by)).right(px(-by))
    }

    pub(super) fn add_network(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shut_networks(cx);
        self.show_switch(window, cx);
    }

    fn pick_network(&mut self, url: String, current: bool, cx: &mut Context<Self>) {
        self.shut_networks(cx);
        if current {
            return;
        }
        self.shared
            .session
            .update(cx, |session, cx| session.switch(url, cx));
    }

    pub(super) fn networks(
        &self,
        open: f32,
        edges: Edges<Pixels>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.networks_width();
        let (nodes, current) = {
            let session = self.shared.session.read(cx).get();
            (
                session.recent_endpoints.clone(),
                session.connected_rpc.clone(),
            )
        };
        let rows: Vec<_> = nodes
            .iter()
            .enumerate()
            .map(|(at, node)| network_row(at, node, node.url == current, palette, cx))
            .collect();
        let head = div()
            .min_h(px(40.))
            .flex()
            .items_end()
            .pb(px(look::gap::XXS))
            .px(px(look::GUTTER))
            .child(
                look::text(look::CAPTION, FontWeight::MEDIUM, palette.muted()).child("Networks"),
            );
        let add = add_row(palette, cx);
        let panel = div()
            .id("networks")
            .control(Role::Dialog, "Networks")
            .debug_selector(|| "networks".to_owned())
            .occlude()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px((open - 1.) * width))
            .w(px(width))
            .flex()
            .flex_col()
            .pt(edges.top)
            .pb(edges.bottom)
            .pl(edges.left)
            .bg(palette.background())
            .border_r_1()
            .border_color(palette.border_strong())
            .child(head)
            .child(
                div()
                    .id("networks/list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(div().border_t_1().border_color(palette.border()).child(add));
        let scrim = div()
            .id("networks/scrim")
            .debug_selector(|| "networks/scrim".to_owned())
            .absolute()
            .inset_0()
            .bg(palette.scrim().opacity(open))
            .occlude()
            .on_click(cx.listener(|root, _, _, cx| root.shut_networks(cx)));
        div()
            .absolute()
            .inset_0()
            .child(scrim)
            .child(ducktape_host::a11y::modal(panel))
            .into_any_element()
    }
}

fn network_row(
    at: usize,
    node: &RecentEndpoint,
    current: bool,
    palette: Palette,
    cx: &mut Context<Root>,
) -> AnyElement {
    let name = match node.network.is_empty() {
        true => node.host().to_owned(),
        false => node.name(),
    };
    let caption = match node.other_chain {
        true => format!("Other chain · {}", node.host()),
        false => node.host().to_owned(),
    };
    let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    let id = SharedString::from(format!("networks/{at}"));
    let selector = id.to_string();
    let (tile, label) = (format!("{selector}/mark"), format!("{selector}/label"));
    let url = node.url.clone();
    let spoken = match current {
        true => format!("{name}, current"),
        false => name.clone(),
    };
    div()
        .id(id)
        .control(Role::Button, spoken)
        .debug_selector(move || selector.clone())
        .min_h(px(look::ROW_TALL))
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .active(|style| style.opacity(look::PRESSED))
        .child(mark(
            tile,
            look::text(look::BODY, FontWeight::MEDIUM, palette.foreground()).child(initial),
            palette,
        ))
        .child(
            div()
                .debug_selector(move || label)
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    look::text(look::BODY, FontWeight::NORMAL, palette.foreground())
                        .truncate()
                        .child(name),
                )
                .child(
                    look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
                        .truncate()
                        .child(caption),
                ),
        )
        .when(current, |row| {
            row.child(
                svg()
                    .path("icons/check.svg")
                    .size(px(look::ICON_ROW))
                    .flex_none()
                    .text_color(palette.foreground()),
            )
        })
        .on_click(cx.listener(move |root, _, _, cx| root.pick_network(url.clone(), current, cx)))
        .into_any_element()
}

fn add_row(palette: Palette, cx: &mut Context<Root>) -> AnyElement {
    div()
        .id("networks/add")
        .control(Role::Button, "Add a network")
        .debug_selector(|| "networks/add".to_owned())
        .h(px(look::SHEET_ROW))
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .px(px(look::GUTTER))
        .active(|style| style.opacity(look::PRESSED))
        .child(mark(
            "networks/add/mark".to_owned(),
            svg()
                .path("icons/plus.svg")
                .size(px(look::ICON_ROW))
                .text_color(palette.foreground()),
            palette,
        ))
        .child(
            look::text(look::BODY, FontWeight::NORMAL, palette.foreground())
                .debug_selector(|| "networks/add/label".to_owned())
                .flex_1()
                .min_w_0()
                .truncate()
                .child("Add a network"),
        )
        .on_click(cx.listener(|root, _, window, cx| root.add_network(window, cx)))
        .into_any_element()
}

fn mark(selector: String, glyph: impl IntoElement, palette: Palette) -> Div {
    div()
        .debug_selector(move || selector)
        .size(px(MARK))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(palette.surface_raised())
        .child(glyph)
}
