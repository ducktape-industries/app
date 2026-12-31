//! Home's network button and drawer. A row sends its displayed address through Root::act;
//! the session owns which connection is current and which it is reaching.

use super::drawn::Heading;
use super::home;
use super::look::{self, Palette, Spoken as _};
use super::{PAGER, Page, Paging, Root, swipe};
use ducktape_host::a11y::{self, Control as _};
use ducktape_host::backend::has_address;
use ducktape_host::backend::{LeadBy, WayThere};
use ducktape_host::haptics::{self, Pressed as _};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::{self, Tween};
use ducktape_host::render::{Bar, Risen, breathing, detent};
use ducktape_host::session::{KnownNetwork, LeadsIn, NetworkAction, networks_of, switcher_tail};
use gpui_kit::component::FocusTrapElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Edges, FocusHandle, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Svg, Transformation, Window, div, px, radians,
    svg,
};
use view_wire::methods::Haptic;

const SHARE_OF_WIDTH: f32 = 0.82;
const TURNING: f32 = 12.;

const RAIL: f32 = look::HIT + 2. * look::gap::SM;

pub(super) struct Keys {
    pub(super) title: FocusHandle,
    panel: FocusHandle,
    close: FocusHandle,
    manage: FocusHandle,
    scroll: ScrollHandle,
}

impl Keys {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            title: cx.focus_handle().tab_stop(true),
            panel: cx.focus_handle(),
            close: cx.focus_handle().tab_stop(true),
            manage: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::default(),
        }
    }
}

/// The switch under way, else how the network answers and `on`.
pub(super) fn caption(heading: &Heading, on: Words, t: Tongue) -> Words {
    match heading.connecting {
        true => home::connecting(
            noded_client::endpoint::host_of(&heading.reaching.said(t)),
            t,
        ),
        false => home::caption(heading, on, t),
    }
}

/// What stands under the network's name over a view: who reads, or why the network does not answer once this phone knows
/// it, since a view that was read stays on screen and says nothing of it.
pub(super) fn under_the_name(heading: &Heading, t: Tongue) -> Words {
    let silence = heading.link.silence().filter(|_| heading.connected);
    let why = silence.and_then(|silence| silence.caption_in_full(&heading.network, t));
    let me = heading.me.as_ref().map(|(_, name)| name.clone());
    why.unwrap_or_else(|| Words::as_is(me.unwrap_or_default()))
}

const AFTER_THE_MARK: f32 = look::gap::SM + look::gap::SM + look::SMALL_BUTTON;

fn under_the_title() -> f32 {
    (look::HEADER + look::TITLE.line() - look::SECONDARY.line()) / 2.
}

/// The header as the bar a view's title row rises into: after the network's mark, the title.
pub(super) fn bar() -> Bar {
    Bar {
        height: px(look::HEADER),
        lead: px(AFTER_THE_MARK + look::gap::LG),
        words: px(look::TITLE.size()),
        middle_of_the_words: px(under_the_title() - look::TITLE.line() / 2.),
    }
}

/// The part of the way a title takes into the header by which the network's name is gone from it.
const NAME_GONE: f32 = 0.45;
const LINE_COMES_FROM: f32 = 0.55;

fn smooth(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

fn down(size: f32, color: Hsla) -> Svg {
    svg()
        .path("icons/chevron-right.svg")
        .with_transformation(Transformation::rotate(radians(std::f32::consts::FRAC_PI_2)))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

fn network_and_reader(network: &str, reader: &Words, reached_for: bool, palette: Palette) -> Div {
    let words = || {
        palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .truncate()
    };
    let reader = (!reader.is_empty()).then(|| Words::as_is(format!(" · {reader}")));
    let network = words()
        .min_w_0()
        .debug_selector(|| "home/networks/title/network".to_owned())
        .child(network.to_owned());
    let reader = reader.map(|reader| {
        words()
            .flex_none()
            .max_w_full()
            .debug_selector(|| "home/networks/title/reader".to_owned())
            .child(reader)
    });
    let both = div().min_w_0().flex().child(network).children(reader);
    div()
        .flex()
        .items_center()
        .gap(px(look::gap::XXS))
        .children(reached_for.then(|| motion::loading_circle(px(TURNING), palette.muted())))
        .child(both)
        .child(down(look::SECONDARY.line(), palette.muted()))
}

/// `risen` is where the title row of the view under it stands, when that view has one that rises
/// into it. The name has the whole bar while that row is under it, whatever the row holds, so it reads
/// the same over every place. It gives way to the title, and the row's own controls come up on the right.
pub(super) fn header(
    shown: &home::Shown,
    caption: Words,
    awaits_the_mark: bool,
    risen: Option<Risen>,
    palette: Palette,
    window: &Window,
    cx: &Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let palette = palette.in_a_bar();
    let heading = &shown.heading;
    let name = &heading.network;
    let reached_for = heading.reached_for() && !awaits_the_mark;
    let place = shown.landing.clone();
    let (its_name, wears) = (name.clone(), heading.mark.clone());
    let its_mark = move || {
        let its_mark = match awaits_the_mark {
            true => ducktape_host::render::mark_place(px(look::SMALL_BUTTON), palette.border()),
            false => {
                mark(&its_name, &wears, look::SMALL_BUTTON, palette).child(place.in_its_place())
            }
        };
        its_mark.into_any_element()
    };
    let its_mark = breathing(its_mark, reached_for, window, cx);
    let title = div()
        .debug_selector(|| "home/networks/name".to_owned())
        .flex()
        .items_center()
        .gap(px(look::gap::XXS))
        .child(
            palette
                .line(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                .min_w_0()
                .child(name.clone()),
        )
        .child(down(look::ICON_ROW, palette.foreground()));
    let gone = risen.map_or(0., |risen| smooth(risen.by / NAME_GONE));
    let room = risen.and_then(|risen| risen.room_as_last_drawn);
    let under_a_title = risen
        .zip(room)
        .filter(|(risen, _)| risen.by > LINE_COMES_FROM);
    let under_a_title = under_a_title.map(|(risen, room)| {
        let follows_the_mark = room.from <= bar().lead;
        let from = match follows_the_mark {
            true => px(AFTER_THE_MARK),
            false => room.from,
        };
        let line = network_and_reader(name, &caption, reached_for, palette)
            .absolute()
            .top(px(under_the_title() + look::HEADER * (1. - risen.by)))
            .left(room.from - from)
            .right_0()
            .opacity(smooth(
                (risen.by - LINE_COMES_FROM) / (1. - LINE_COMES_FROM),
            ));
        div()
            .id("home/networks/title")
            .debug_selector(|| "home/networks/title".to_owned())
            .block_mouse_except_scroll()
            .absolute()
            .top_0()
            .left(from)
            .w((room.to - from).max(px(0.)))
            .h(px(look::HEADER))
            .active(|style| style.opacity(look::PRESSED))
            .on_press(cx.listener(|root, _, _, cx| root.open_networks(cx)))
            .child(a11y::said_otherwise(line))
    });
    let edge = px(look::gap::SM);
    let after_the_name = room.map_or(edge, |room| {
        let beside_the_title = window.viewport_size().width - room.to;
        edge + (beside_the_title - edge) * gone
    });
    let has_a_caption = reached_for | !caption.is_empty();
    let under_the_name = has_a_caption.then(|| {
        div()
            .flex()
            .items_center()
            .gap(px(look::gap::XXS))
            .children(reached_for.then(|| motion::loading_circle(px(TURNING), palette.muted())))
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .min_w_0()
                    .when(!heading.connecting, |text| text.truncate())
                    .child(caption.clone()),
            )
    });
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .relative()
        .top(px(-look::gap::XS * gone))
        .opacity(1. - gone)
        .child(title)
        .children(under_the_name);
    let switch = say!(t, switch_network);
    let said = [switch, Words::as_is(name.clone()), caption].into_iter();
    let button = div()
        .id("home/networks")
        .debug_selector(|| "home/networks".to_owned())
        .track_focus(&shown.network_title)
        .control(
            Role::Button,
            Words::joined(said.filter(|said| !said.is_empty()), ", "),
        )
        .when(gone < 1., |button| button.flex_1())
        .min_w_0()
        .min_h(px(look::HEADER))
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .pl(px(look::gap::SM))
        .child(its_mark)
        .children((gone < 1.).then_some(words))
        .active(|style| style.opacity(look::PRESSED))
        .on_press(cx.listener(|root, _, _, cx| root.open_networks(cx)));
    let here = match name.is_empty() {
        true => say!(t, home),
        false => Words::as_is(name.clone()),
    };
    let heading = div()
        .id("home/title")
        .absolute()
        .inset_0()
        .control(Role::Heading, here.clone())
        .aria_value(SharedString::from(here));
    let heading = a11y::at_level(heading, 1);
    div()
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .pl(edge)
        .pr(after_the_name)
        .children(risen.is_none().then_some(heading))
        .border_b_1()
        .border_color(match risen {
            Some(Risen {
                by, alone: true, ..
            }) => palette.border().opacity(smooth((by - 0.6) / 0.4)),
            Some(_) => palette.border().opacity(0.),
            None => palette.border(),
        })
        .child(a11y::keyboard(button, palette.foreground()))
        .children(under_a_title)
}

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

fn drawer_width(width: f32) -> f32 {
    (width * SHARE_OF_WIDTH).max(1.)
}

impl Root {
    fn open_networks(&mut self, cx: &mut Context<Self>) {
        let from = self.networks_open_now(cx);
        self.paging = None;
        self.finger_lifts(cx);
        self.settle_networks(from, true, 0., cx);
    }

    pub(super) fn focus_networks(&self, window: &mut Window, cx: &mut Context<Self>) {
        let blocked = self.sheet.is_some() || self.alert.is_some() || self.consent.is_some();
        if blocked {
            return;
        }
        let keys = &self.network_keys;
        let inside = keys.panel.contains_focused(window, cx);
        match self.drawer {
            Some(Drawer::Open | Drawer::Settling { open: true, .. }) if !inside => {
                keys.close.focus(window, cx);
            }
            None | Some(Drawer::Settling { open: false, .. }) => {
                let needs_title = inside || window.focused(cx).is_none();
                if needs_title {
                    keys.title.focus(window, cx);
                }
            }
            _ => {}
        }
    }

    fn networks_width(&self) -> f32 {
        drawer_width(self.width)
    }

    pub(super) fn pulls_networks(&self, cx: &App) -> bool {
        let stack = self.stack.read(cx);
        let at_the_bars_left_end = stack.tab() == stack.first();
        let rightward = self.along(self.width).is_some_and(|along| along > 0.);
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

    fn networks_held_open(&self, from: f32, width: f32) -> f32 {
        let travel = self.swipe.map_or(0., |(x, _)| x);
        (from + travel / drawer_width(width)).clamp(0., 1.)
    }

    fn networks_open_now(&self, cx: &App) -> f32 {
        match self.drawer {
            None => 0.,
            Some(Drawer::Held { from }) => self.networks_held_open(from, self.width),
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
        let open = self.networks_open_now(cx);
        let speed = self.finger_lifts(cx);
        let Some(Drawer::Held { from }) = self.drawer else {
            return;
        };
        let width = self.networks_width();
        let was_open = from > 0.5;
        let stays_open = match goes {
            true => swipe::crosses(open * width, speed, width),
            false => was_open,
        };
        if stays_open != was_open {
            haptics::play(Haptic::Touch);
        }
        self.settle_networks(open, stays_open, speed / width, cx);
    }

    pub(super) fn shut_networks(&mut self, cx: &mut Context<Self>) {
        if self.drawer.is_none() {
            return;
        }
        let open = self.networks_open_now(cx);
        self.finger_lifts(cx);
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

    pub(super) fn networks_drawn(
        &self,
        page: Page,
        width: f32,
        window: &Window,
        cx: &App,
    ) -> Option<f32> {
        if !self.at_first(page, cx) {
            return None;
        }
        let open = match self.drawer? {
            Drawer::Held { from } => self.networks_held_open(from, width),
            Drawer::Settling { tween, open } if tween.done(motion::now(cx)) => match open {
                true => 1.,
                false => return None,
            },
            Drawer::Settling { tween, .. } => tween.frame(window, cx),
            Drawer::Open => 1.,
        };
        Some(open.clamp(0., 1.))
    }

    pub(super) fn networks_shifted(
        &self,
        layer: Stateful<Div>,
        open: Option<f32>,
        width: f32,
    ) -> Stateful<Div> {
        let Some(open) = open else {
            return layer;
        };
        let by = open * drawer_width(width);
        layer.left(px(by)).right(px(-by))
    }

    pub(super) fn act(
        &mut self,
        action: NetworkAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.shared.session.clone();
        match action {
            NetworkAction::Switch(node) => self.switch_network(node, cx),
            NetworkAction::Add => self.show_switch(window, cx),
            NetworkAction::Manage => {
                self.show_settings(super::account::Part::Networks, cx);
            }
            NetworkAction::Forget(node) => {
                session.update(cx, |session, cx| session.forget(&node, cx))
            }
            NetworkAction::Leave(node) => {
                session.update(cx, |session, cx| session.forget_network(&node, cx))
            }
            NetworkAction::Verify(on) => {
                session.update(cx, |session, cx| session.set_verification(on, cx))
            }
            NetworkAction::Move(node, to) => {
                (self.shared.known).update(cx, |known, cx| known.move_network(&node, to, cx))
            }
            NetworkAction::Apart(_) => {}
        }
    }

    pub(super) fn switch_network(&mut self, node: String, cx: &mut Context<Self>) {
        self.shared
            .session
            .update(cx, |session, cx| session.switch(node, cx));
    }

    pub(super) fn pick_from_drawer(
        &mut self,
        action: NetworkAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shut_networks(cx);
        self.act(action, window, cx);
    }

    pub(super) fn networks(
        &self,
        open: f32,
        width: f32,
        edges: Edges<Pixels>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let width = drawer_width(width);
        let networks = networks_of(
            self.shared.known.read(cx).get(),
            self.shared.session.read(cx).get(),
        );
        let rows: Vec<_> = networks
            .iter()
            .enumerate()
            .map(|(at, network)| {
                let row = network_row(at, network, &self.network_keys.scroll, palette, window, cx);
                let under = network.current().then(|| self.leads_in(cx));
                let under = under.map(|shown| leads_in_row(&shown, palette, cx));
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(row)
                    .children(under)
            })
            .collect();
        let close = div()
            .id("networks/close")
            .debug_selector(|| "networks/close".to_owned())
            .control(Role::Button, say!(t, close_networks))
            .track_focus(&self.network_keys.close)
            .flex_none()
            .size(px(look::HIT))
            .flex()
            .items_center()
            .justify_center()
            .active(|style| style.opacity(look::PRESSED))
            .child(
                svg()
                    .path("icons/x.svg")
                    .size(px(look::ICON_HIT))
                    .text_color(palette.foreground()),
            )
            .on_press(cx.listener(|root, _, _, cx| root.shut_networks(cx)));
        let head = div()
            .flex_none()
            .min_h(px(look::HEADER))
            .mb(px(look::gap::SM))
            .flex()
            .items_center()
            .pl(px(RAIL + look::GUTTER))
            .pr(px(look::gap::SM))
            .child(
                palette
                    .in_a_bar()
                    .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                    .flex_1()
                    .min_w_0()
                    .heads("networks/title", 1, say!(t, networks)),
            )
            .child(a11y::keyboard(close, palette.foreground()));
        let tail: Vec<_> = switcher_tail()
            .into_iter()
            .map(|action| tail_row(action, &self.network_keys.manage, palette, cx))
            .collect();
        let panel = div()
            .id("networks")
            .control(Role::Dialog, say!(t, networks))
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
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(edges.left + px(RAIL))
                    .bg(palette.sidebar()),
            )
            .child(head)
            .child(
                look::scrolls("networks/list", say!(t, networks), palette)
                    .track_scroll(&self.network_keys.scroll)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .children(rows),
            )
            .when(!tail.is_empty(), |panel| {
                panel.child(
                    div()
                        .flex_none()
                        .border_t_1()
                        .border_color(palette.border())
                        .children(tail),
                )
            });
        let scrim = div()
            .id("networks/scrim")
            .debug_selector(|| "networks/scrim".to_owned())
            .absolute()
            .inset_0()
            .bg(palette.scrim().opacity(open))
            .occlude()
            .on_press(cx.listener(|root, _, _, cx| root.shut_networks(cx)));
        let panel = match self.drawer {
            Some(Drawer::Settling { open: false, .. }) => a11y::leaving(panel),
            _ => a11y::modal(panel),
        };
        div()
            .absolute()
            .inset_0()
            .child(scrim)
            .child(panel)
            .focus_trap("networks/around", &self.network_keys.panel)
            .into_any_element()
    }
}

fn network_row(
    at: usize,
    network: &KnownNetwork,
    scroll: &ScrollHandle,
    palette: Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let node = network.node_in_use();
    let current = network.current();
    let name = match network.name.is_empty() {
        true => node.host().to_owned(),
        false => network.name.clone(),
    };
    let host = has_address(&node.url).then(|| node.host().to_owned());
    let caption = (network.chain_told_apart().into_iter())
        .chain(host)
        .collect::<Vec<_>>()
        .join(" · ");
    let id = SharedString::from(format!("networks/{}", node.url));
    let row = window.use_keyed_state(id.clone(), cx, |_, cx| {
        (
            cx.focus_handle().tab_stop(true),
            std::cell::Cell::new(false),
        )
    });
    let (focus, was_focused) = row.read(cx);
    let focused = focus.is_focused(window);
    let entered = !was_focused.replace(focused) && focused;
    if entered {
        scroll.scroll_to_item(at);
    }
    let selector = id.to_string();
    let (tile, label) = (format!("{selector}/mark"), format!("{selector}/label"));
    let picked = NetworkAction::Switch(node.url.clone());
    let weight = match current {
        true => FontWeight::SEMIBOLD,
        false => FontWeight::MEDIUM,
    };
    let current_said = current.then(|| say!(Tongue::of(cx), current_in_text));
    let spoken = [name.clone(), caption.clone()].map(Words::as_is);
    let spoken = (spoken.into_iter().chain(current_said)).filter(|said| !said.is_empty());
    let spoken = Words::joined(spoken, ", ");
    let button = div()
        .id(id)
        .control(Role::Button, spoken)
        .track_focus(focus)
        .debug_selector(move || selector.clone())
        .relative()
        .min_h(px(look::ROW_TALL))
        .flex_none()
        .flex()
        .items_center()
        .pr(px(look::gap::SM))
        .active(|style| style.opacity(look::PRESSED))
        .when(current, |row| {
            row.child(
                div()
                    .absolute()
                    .inset_0()
                    .left(px(RAIL))
                    .bg(palette.accent_soft()),
            )
        })
        .child(
            rail_cell(mark(&name, &network.mark, look::HIT, palette).debug_selector(move || tile))
                .when(current, |cell| {
                    cell.child(
                        div()
                            .absolute()
                            .left_0()
                            .w(px(look::gap::XXS))
                            .h(px(look::HIT))
                            .bg(palette.accent()),
                    )
                }),
        )
        .child(
            div()
                .debug_selector(move || label)
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .py(px(look::gap::XS))
                .pl(px(look::GUTTER))
                .pr(px(look::gap::SM))
                .child(
                    palette
                        .text(look::BODY, weight, palette.foreground())
                        .child(name),
                )
                .when(!caption.is_empty(), |words| {
                    words.child(
                        palette
                            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                            .child(caption),
                    )
                }),
        )
        .when(current, |row| {
            row.child(
                div()
                    .size(px(look::HIT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("icons/check.svg")
                            .size(px(look::ICON_ROW))
                            .text_color(palette.foreground()),
                    ),
            )
        })
        .on_press(cx.listener(move |root, _, window, cx| {
            root.pick_from_drawer(picked.clone(), window, cx)
        }));
    a11y::keyboard(detent(button), palette.foreground()).into_any_element()
}

/// What leads others to the network in hand, under its name: a press shows it to scan, to copy and to send.
fn leads_in_row(shown: &LeadsIn, palette: Palette, cx: &mut Context<Root>) -> AnyElement {
    let t = Tongue::of(cx);
    let title = shown.title(t);
    let to = match &shown.way_there {
        WayThere::By(lead) => Words::as_is(match lead.by {
            LeadBy::Link => lead.to.clone(),
            LeadBy::Address => noded_client::endpoint::host_of(&lead.to).to_owned(),
        }),
        WayThere::Nothing => say!(t, none_yet),
        WayThere::Unheard => say!(t, not_heard_yet),
    };
    let spoken = Words::joined([title.clone(), to.clone()], ", ");
    let button = div()
        .id("networks/leads-in")
        .debug_selector(|| "networks/leads-in".to_owned())
        .control(Role::Button, spoken)
        .min_h(px(look::ROW_TALL))
        .ml(px(RAIL))
        .flex()
        .items_center()
        .pr(px(look::gap::SM))
        .border_b_1()
        .border_color(palette.border())
        .active(|style| style.opacity(look::PRESSED))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py(px(look::gap::XS))
                .pl(px(look::GUTTER))
                .pr(px(look::gap::SM))
                .child(
                    palette
                        .text(look::SECONDARY, FontWeight::NORMAL, palette.foreground())
                        .child(title),
                )
                .child(
                    palette
                        .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                        .child(to),
                ),
        )
        .child(
            div()
                .size(px(look::HIT))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path("icons/qr-code.svg")
                        .size(px(look::ICON_HIT))
                        .text_color(palette.foreground()),
                ),
        )
        .on_press(cx.listener(|root, _, _, cx| root.show_leads_in(cx)));
    a11y::keyboard(detent(button), palette.foreground()).into_any_element()
}

fn tail_row(
    action: NetworkAction,
    manage: &FocusHandle,
    palette: Palette,
    cx: &mut Context<Root>,
) -> AnyElement {
    let t = Tongue::of(cx);
    let (id, label, icon) = match action {
        NetworkAction::Manage => (
            "networks/manage",
            say!(t, manage_networks),
            "icons/server.svg",
        ),
        _ => ("networks/add", say!(t, add_network_dots), "icons/plus.svg"),
    };
    let button = div()
        .id(id)
        .when(action == NetworkAction::Manage, |button| {
            button.track_focus(manage)
        })
        .control(Role::Button, label.clone())
        .debug_selector(move || id.to_owned())
        .min_h(px(look::SHEET_ROW))
        .flex()
        .items_center()
        .pr(px(look::GUTTER))
        .active(|style| style.opacity(look::PRESSED))
        .child(rail_cell(
            div()
                .debug_selector(move || format!("{id}/mark"))
                .size(px(look::HIT))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path(icon)
                        .size(px(look::ICON_HIT))
                        .text_color(palette.foreground()),
                ),
        ))
        .child(
            palette
                .line(look::BODY, FontWeight::MEDIUM, palette.foreground())
                .pl(px(look::GUTTER))
                .debug_selector(move || format!("{id}/label"))
                .flex_1()
                .min_w_0()
                .child(label),
        )
        .on_press(cx.listener(move |root, _, window, cx| {
            root.pick_from_drawer(action.clone(), window, cx)
        }));
    a11y::keyboard(detent(button), palette.foreground()).into_any_element()
}

fn rail_cell(tile: Div) -> Div {
    div()
        .relative()
        .flex_none()
        .w(px(RAIL))
        .flex()
        .items_center()
        .justify_center()
        .child(tile)
}

pub(super) fn mark(
    name: &str,
    worn: &ducktape_host::render::Worn,
    size: f32,
    palette: Palette,
) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(ducktape_host::render::network_mark(
            worn,
            px(size),
            palette
                .in_a_mark()
                .text(look::TITLE, FontWeight::MEDIUM, palette.foreground())
                .bg(palette.surface_raised())
                .child(a11y::said_otherwise(div().child(home::initial(name)))),
        ))
}
