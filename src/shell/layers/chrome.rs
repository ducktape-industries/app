//! The console's chrome, in the layout the prefs pick: the menu bar across
//! the window's top (the programs as tabs, then Search (⌘K),
//! the bell, the node's breath, who is signed in, and Settings), or the
//! sidebar down its left (`sidebar.rs`: the network's name, Search,
//! the `sidebar` program's view, then the same buttons along its foot); and the menus
//! hanging from its buttons (`menus.rs`, `bell.rs`). In the Headless layout a
//! pop-out's header carries the bell, the node's status and the account
//! (`header`), their menus hanging in that window. `Chrome` itself is thin
//! and uncached: it lays out its parts (`part.rs`), each a cached view over
//! a slice of its own, so what moves draws the one part that shows it, and
//! the sidebar program's view wakes its slot alone. The tools (the bar, or
//! the sidebar's foot) write one thing, `DotSlot`: where the node button's 12px well was laid out, read at
//! prepaint and committed after the frame when it moved. What is placed
//! against the chrome reads where it sits off `chrome_inset`. In both layouts the network rail
//! (`network_rail.rs`) stands down the window's left edge; Headless keeps the network button.
//!
//! Each open menu hangs beside its button (`footed`), deferred and
//! anchored to the button's corner 4px past the chrome; the backdrop under
//! it (a click on it closes the menu, and presses stay off the desk) is a
//! deferred child of the tools drawn first. An open menu's ages are drawn again
//! when a word of theirs is due to change, while the window is active
//! (`words_stand`). A menu's keys: the arrows step
//! its rows; Tab past its ends, or anything else that takes the keys out of
//! it, closes it and leaves them where they went (`keys_left`; owner,
//! 2026-09-28).

use super::super::entities::{
    Account, Away, Bar, ChromeDrawn, ChromeFrame, Derived, DotSlot, Entities, HeadDrawn,
    MenuStates, Net, NetworksDrawn, Notifications, Observed, Overlay, Overlays, Popover, Prefs,
    Session, SidebarSlot, Slice, Stands, WindowEntities, Windows,
};
use super::super::ink::{self, Copies, Ink, done_for_a_moment, mono, sans, words};
use super::super::{PaneMessage, WindowKey, WindowRoot, chord_label, keys, panes, screens, theme};
use crate::a11y::Control as _;
use crate::render::pointer::{Load, lifts};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion;
use ducktape_host::render::Landing;
use ducktape_host::session::{Cleared, Link, Standing};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

mod bell;
mod menus;
mod network_rail;
mod part;
mod refused;
mod sidebar;

use part::Part;
use refused::SteppedOut;

pub(in crate::shell) use network_rail::NETWORK_RAIL;

pub(in crate::shell) const BAR: f32 = 36.;
const HANGING_EDGE: f32 = 1.;
const MENU_MARGIN: f32 = 8.;

pub(in crate::shell) const MENU_SIZE: (f32, f32) = (400., 560.);
pub(in crate::shell) const SIDEBAR: f32 = 220.;
const SIDEBAR_FOOTER_HEIGHT: f32 = 40.;

/// Where a menu hangs from what opened it.
#[derive(Clone, Copy)]
enum Hang {
    /// From a button, as the layout places its menus.
    From(Anchor),
    /// Beside a rail tile, whatever the layout.
    Beside,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell) struct Inset {
    pub(in crate::shell) top: f32,
    pub(in crate::shell) left: f32,
    pub(in crate::shell) menus: f32,
    pub(in crate::shell) alone: bool,
}

pub(in crate::shell) fn sidebar_width(prefs: &Prefs, window: &Window) -> f32 {
    sidebar_width_of(prefs.sidebar_width, window)
}

pub(in crate::shell) fn sidebar_width_of(chosen: Option<f32>, window: &Window) -> f32 {
    let room = f32::from(window.viewport_size().width);
    chosen.map_or(SIDEBAR, |width| sidebar_fitted(width, room))
}

pub(in crate::shell) fn sidebar_fitted(width: f32, room: f32) -> f32 {
    let beside = room - NETWORK_RAIL - crate::ui::layout::MIN_WIDTH;
    width.clamp(SIDEBAR, beside.max(SIDEBAR))
}

pub(in crate::shell) fn view_inset() -> Inset {
    Inset {
        top: super::TITLE,
        left: 0.,
        menus: super::TITLE,
        alone: false,
    }
}

pub(in crate::shell) fn chrome_inset(layout: crate::backend::Layout, sidebar: f32) -> Inset {
    match layout {
        crate::backend::Layout::MenuBar => Inset {
            top: BAR,
            left: NETWORK_RAIL,
            menus: BAR,
            alone: false,
        },
        crate::backend::Layout::Headless => Inset {
            top: BAR,
            left: 0.,
            menus: BAR,
            alone: false,
        },
        crate::backend::Layout::Sidebar => Inset {
            top: 0.,
            left: NETWORK_RAIL + sidebar,
            menus: SIDEBAR_FOOTER_HEIGHT,
            alone: false,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Group(&'static str),
    Program(&'static str),
}

pub(in crate::shell) struct Chrome {
    windows: Entity<Windows>,
    key: WindowKey,
    kind: crate::shell::WindowKind,
    sidebar: Entity<SidebarSlot>,
    window: WeakEntity<WindowRoot>,
    drawn: Entity<Derived<ChromeDrawn>>,
    tools: Entity<Part<ChromeDrawn>>,
    networks: Entity<Part<NetworksDrawn>>,
    head: Entity<Part<HeadDrawn>>,
    find: Entity<Part<bool>>,
    frame: Observed<Derived<ChromeFrame>>,
    net: Net,
    session: Entity<Session>,
    account: Entity<Account>,
    notifications: Entity<Notifications>,
    overlays: Entity<Overlays>,
    stands: Stands,
    landing: Landing,
    prefs: Entity<Slice<Prefs>>,
    dot: Entity<DotSlot>,
    pub(in crate::shell) menu: FocusHandle,
    stop: FocusHandle,
    /// The keys' handle of each network's tile, by its node.
    tiles: std::collections::HashMap<String, FocusHandle>,
    rail_cursor: Option<Row>,
    rail_scroll: ScrollHandle,
    bar_needs: f32,
    bar_made: u64,
    bar_drawn: Option<f32>,
    sidebar_held: Option<(f32, f32)>,
    slot_seat: Option<(u64, Subscription)>,
    ages: Option<Task<()>>,
    bell_rows: Option<bell::BellRows>,
    stepped_out: Option<SteppedOut>,
    was_away: bool,
    reached_again: Option<rt::time::Instant>,
    _subscriptions: [Subscription; 6],
}

impl Chrome {
    pub(in crate::shell) fn new(
        app: Entities,
        key: WindowKey,
        own: &WindowEntities,
        desk_window: WeakEntity<WindowRoot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (session, account, notifications, prefs) = (
            app.session.clone(),
            app.account.clone(),
            app.notifications.clone(),
            app.prefs.clone(),
        );
        let (stop, menu) = (cx.focus_handle().tab_stop(true), cx.focus_handle());
        let subscriptions = [
            cx.on_blur(&stop, window, |this, _, cx| {
                if this.rail_cursor.take().is_some() {
                    this.tools_moved(cx);
                }
            }),
            cx.on_focus_out(&menu, window, |this, _, window, cx| {
                this.keys_left(window, cx)
            }),
            cx.observe_in(&own.overlays, window, |this, overlays, window, cx| {
                let open = *overlays.read(cx).get();
                this.bell_follows(&open, window, cx);
            }),
            cx.subscribe_in(
                &notifications,
                window,
                |this, _, cleared: &Cleared, window, cx| this.bell_cleared(cleared, window, cx),
            ),
            cx.observe_in(&notifications, window, |this, _, window, cx| {
                this.bell_rows_moved(window, cx)
            }),
            cx.observe(&own.frame, |this, _, cx| this.mark_follows(cx)),
        ];
        let mut this = Self {
            key,
            window: desk_window,
            drawn: own.chrome.clone(),
            tools: Part::new(key, &own.chrome, Self::tools, "renders.chrome", cx),
            networks: Part::new(
                key,
                &own.networks,
                Self::network_rail,
                "renders.networks",
                cx,
            ),
            head: Part::new(key, &own.head, Self::sidebar_head, "renders.head", cx),
            find: Part::new(key, &own.dark, Self::sidebar_search, "renders.search", cx),
            frame: Observed::new(&own.frame, cx),
            kind: own.kind,
            sidebar: own.sidebar.clone(),
            net: own.net.clone(),
            session,
            account,
            notifications,
            overlays: own.overlays.clone(),
            stands: own.stands.clone(),
            landing: own.landing.clone(),
            prefs,
            dot: own.dot.clone(),
            windows: app.windows,
            menu,
            stop,
            rail_cursor: None,
            tiles: Default::default(),
            rail_scroll: ScrollHandle::default(),
            bar_needs: 0.,
            bar_made: 0,
            bar_drawn: None,
            sidebar_held: None,
            slot_seat: None,
            ages: None,
            bell_rows: None,
            stepped_out: None,
            was_away: false,
            reached_again: None,
            _subscriptions: subscriptions,
        };
        let open = *own.overlays.read(cx).get();
        this.bell_follows(&open, window, cx);
        let frame = this.frame.read(cx).get();
        this.was_away = frame.away.is_some();
        let refused = frame.refused.clone();
        this.stepped_out = refused.map(|refused| SteppedOut::standing(refused, motion::now(cx)));
        this
    }

    fn keys_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.contains_focused(window, cx) {
            return;
        }
        let open = match *self.overlays.read(cx).get() {
            Some(open @ (Overlay::Network | Overlay::Menu(_))) => open,
            _ => return,
        };
        self.overlays
            .update(cx, |overlays, cx| overlays.close_by_keys(open, cx));
    }

    fn tools_moved(&self, cx: &mut App) {
        self.tools.update(cx, |_, cx| cx.notify())
    }

    fn words_stand(
        &self,
        menu: Option<&MenuStates>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        let menu = menu.filter(|_| window.is_window_active())?;
        let now = crate::runtime::notify::wall();
        let stand = match menu {
            MenuStates::Node(states) => menus::node_words_stand_for(states, now),
            MenuStates::Notifications { .. } => (self.notifications.read(cx).row_times())
                .into_iter()
                .map(|at| crate::clock::compact_notification_age_stands_for(at, now))
                .min(),
            _ => None,
        }?;
        let stand = std::time::Duration::from_secs(stand.unsigned_abs());
        Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(stand).await;
            let _ = this.update(cx, |this, cx| this.tools_moved(cx));
        }))
    }

    fn on_notifications<Moved: 'static>(
        &self,
        call: impl Fn(&mut Notifications, &mut Context<Notifications>) -> Moved + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let notifications = self.notifications.clone();
        move |cx| {
            notifications.update(cx, |notifications, cx| call(notifications, cx));
        }
    }

    fn says_after(&self, run: impl Fn(&mut App) + 'static, said: Words) -> Box<dyn Fn(&mut App)> {
        Box::new(move |cx| {
            run(cx);
            crate::shell::spoken::say(said.clone(), cx);
        })
    }

    fn on_windows(
        &self,
        call: impl Fn(&mut Windows, &mut Context<Windows>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let windows = self.windows.clone();
        move |cx| windows.update(cx, |windows, cx| call(windows, cx))
    }

    fn on_network(
        &self,
        action: ducktape_host::session::NetworkAction,
    ) -> impl Fn(&mut App) + 'static {
        let from = self.session.clone();
        self.on_windows(move |windows, cx| windows.act(action.clone(), &from, cx))
    }

    fn closing(
        &self,
        menu: Overlay,
        run: impl Fn(&mut App) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let overlays = self.overlays.clone();
        move |cx| {
            overlays.update(cx, |overlays, cx| overlays.close(menu, cx));
            run(cx)
        }
    }

    fn on_session(
        &self,
        call: impl Fn(&mut Session, &mut Context<Session>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let session = self.session.clone();
        move |cx| session.update(cx, |session, cx| call(session, cx))
    }

    fn on_account(
        &self,
        call: impl Fn(&mut Account, &mut Context<Account>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let account = self.account.clone();
        move |cx| account.update(cx, |account, cx| call(account, cx))
    }

    fn overlaying(
        &self,
        change: impl Fn(&mut Overlays, &mut Context<Overlays>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let overlays = self.overlays.clone();
        move |cx| overlays.update(cx, &change)
    }

    fn menu_row(
        &self,
        id: impl Into<SharedString>,
        label: Words,
        run: impl Fn(&mut App) + 'static,
        ink: &Ink,
    ) -> Stateful<Div> {
        row_of(id.into(), label.clone(), label, run, ink)
    }

    fn inset(&self, window: &Window, cx: &App) -> Inset {
        if self.in_a_view(cx) {
            let (inset, notice) = (view_inset(), self.stands.tall());
            return Inset {
                top: inset.top + notice,
                menus: inset.menus + notice,
                ..inset
            };
        }
        let bar = &self.drawn.read(cx).get().bar;
        chrome_inset(bar.layout, sidebar_width_of(bar.sidebar_width, window))
    }

    fn alone(&self, _: &App) -> bool {
        matches!(self.kind, crate::shell::WindowKind::Dialog(_))
    }

    fn alone_card(
        &self,
        id: &'static str,
        role: Role,
        name: Words,
        body: impl IntoElement,
        ink: &Ink,
    ) -> AnyElement {
        let reads = div()
            .id(SharedString::from(format!("{id}-body")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(body);
        let reads = crate::a11y::scrolls(reads, Role::Group, name.clone(), ink.ink);
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .control(role, name)
            .track_focus(&self.menu)
            .size_full()
            .flex()
            .flex_col()
            .bg(ink.bg)
            .text_color(ink.ink)
            .child(reads)
            .into_any_element()
    }

    fn in_a_view(&self, _: &App) -> bool {
        matches!(self.kind, crate::shell::WindowKind::View { .. })
    }

    fn menu_room(&self, window: &Window, cx: &App) -> f32 {
        let clear = match self.drawn.read(cx).get().bar.layout {
            crate::backend::Layout::MenuBar | crate::backend::Layout::Headless => 8.,
            crate::backend::Layout::Sidebar => 4. + BAR + 4.,
        };
        f32::from(window.viewport_size().height)
            - self.inset(window, cx).menus
            - clear
            - 2. * HANGING_EDGE
    }

    fn backdrop(&self, id: &'static str, closes: Overlay, window: &Window, cx: &App) -> AnyElement {
        let close = self.overlaying(move |overlays, cx| overlays.close(closes, cx));
        let viewport = window.viewport_size();
        let inset = self.inset(window, cx);
        let cover = div()
            .id(SharedString::from(format!("{id}-backdrop")))
            .w((viewport.width - px(inset.left)).max(px(0.)))
            .h((viewport.height - px(inset.top)).max(px(0.)))
            .occlude()
            .on_click(move |_, _, cx| close(cx));
        let placed = anchored()
            .position(point(px(inset.left), px(inset.top)))
            .child(cover);
        deferred(placed)
            .with_priority(crate::render::deferred::HOST_BAND + 1)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments, reason = "one shape, four menus")]
    fn hanging(
        &self,
        id: &'static str,
        role: Role,
        name: Words,
        hang: Hang,
        width: f32,
        body: impl IntoElement,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = f32::from(window.viewport_size().width) - 2. * MENU_MARGIN;
        let card = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .control(role, name)
            .occlude()
            .flex()
            .flex_col()
            .bg(ink.bg)
            .text_color(ink.ink)
            .border(px(HANGING_EDGE))
            .border_color(ink.line)
            .shadow_lg()
            .w(px(width.min(room.max(0.))))
            .child(body);
        let corner = div()
            .absolute()
            .size_0()
            .track_focus(&self.menu)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let down = match event.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    _ => return,
                };
                if this.bell_rows_take(event, down, window) {
                    return;
                }
                let step = |window: &mut Window, cx: &mut App, down| match down {
                    true => window.focus_next(cx),
                    false => window.focus_prev(cx),
                };
                cx.stop_propagation();
                step(window, cx, down);
                if !this.menu.contains_focused(window, cx) {
                    step(window, cx, !down);
                }
            }))
            .key_context(keys::MENU)
            .on_action(cx.listener(|this, _: &keys::MenuTab, window, cx| {
                window.focus_next(cx);
                this.keys_left(window, cx);
            }))
            .on_action(cx.listener(|this, _: &keys::MenuTabBack, window, cx| {
                window.focus_prev(cx);
                this.keys_left(window, cx);
            }));
        use crate::backend::Layout;
        let (anchor, corner) = match (self.drawn.read(cx).get().bar.layout, hang) {
            (_, Hang::Beside) => (Anchor::TopLeft, corner.top_0().right(px(-5.))),
            (Layout::MenuBar | Layout::Headless, Hang::From(Anchor::TopLeft)) => {
                (Anchor::TopLeft, corner.bottom(px(-5.)).left_0())
            }
            (Layout::MenuBar | Layout::Headless, Hang::From(anchor)) => {
                (anchor, corner.bottom(px(-5.)).right_0())
            }
            (Layout::Sidebar, Hang::From(Anchor::TopLeft)) => {
                (Anchor::TopLeft, corner.top_0().right(px(-5.)))
            }
            (Layout::Sidebar, Hang::From(_)) => (Anchor::BottomLeft, corner.top(px(-5.)).left_0()),
        };
        deferred(
            corner.child(
                anchored()
                    .anchor(anchor)
                    .snap_to_window_with_margin(px(MENU_MARGIN))
                    .child(card),
            ),
        )
        .with_priority(crate::render::deferred::HOST_BAND + 2)
        .into_any_element()
    }

    fn footed(button: Stateful<Div>, menu: Option<AnyElement>) -> Div {
        div()
            .relative()
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(button)
            .children(menu)
    }

    fn hung((button, menu): (Stateful<Div>, Option<AnyElement>)) -> AnyElement {
        match menu {
            Some(menu) => Self::footed(button, Some(menu)).into_any_element(),
            None => button.into_any_element(),
        }
    }

    fn popover(
        &self,
        which: Popover,
        width: f32,
        body: impl IntoElement,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let (id, name) = match which {
            Popover::Node => ("node-status", t.says("Node status", "노드 상태")),
            Popover::Account => ("account-menu", t.says("Account", "계정")),
            Popover::Notifications => ("notifications", t.says("Notifications", "알림")),
            Popover::Group(group) => ("group-menu", Words::as_is(group)),
            Popover::NetworkTile(_) => ("network-tile-menu", t.says("Network", "네트워크")),
        };
        if self.alone(cx) {
            return self.alone_card(id, Role::Dialog, name, body, ink);
        }
        let room = self.menu_room(window, cx);
        let body = div()
            .id(SharedString::from(format!("{id}-body")))
            .max_h(px(room.max(0.)))
            .overflow_y_scroll()
            .child(body);
        let body = crate::a11y::scrolls(body, Role::Group, name.clone(), ink.ink);
        self.hanging(
            id,
            Role::Dialog,
            name,
            Hang::From(Anchor::TopRight),
            width,
            body,
            ink,
            window,
            cx,
        )
    }

    fn menu_rows(
        &self,
        id: &'static str,
        rows: impl IntoIterator<Item = impl IntoElement>,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        div()
            .id(SharedString::from(format!("{id}-rows")))
            .max_h(px(self.menu_room(window, cx).max(0.)))
            .overflow_y_scroll()
            .shows_what_keys_reach()
            .children(rows)
    }
}

fn row_of(
    id: SharedString,
    name: Words,
    shown: impl IntoElement,
    run: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> Stateful<Div> {
    let surface = ink.surface;
    crate::a11y::keyboard(
        sans(400, 14.)
            .id(id)
            .control(Role::MenuItem, name)
            .h(px(36.))
            .px(px(16.))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .hover(move |style| style.bg(surface))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                run(cx)
            })
            .child(shown),
        ink.ink,
    )
}

/// A menu's row that copies `text`, and says in its own place for a moment that it did.
#[derive(IntoElement)]
struct CopyRow {
    id: SharedString,
    label: Words,
    text: String,
    ink: Ink,
}

impl RenderOnce for CopyRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let copies = Copies::of(&self.id, window, cx);
        let copied = ducktape_host::locale::says(cx, "Copied", "복사됨");
        let shown = done_for_a_moment(
            copies.times(cx),
            div().child(crate::a11y::said_otherwise(div().child(copied))),
            div().child(self.label.clone()),
        );
        let text = self.text;
        let run = move |cx: &mut App| copies.copy(text.clone(), cx);
        row_of(self.id, self.label, shown, run, &self.ink)
    }
}

fn item(
    id: &'static str,
    name: Words,
    open: bool,
    popup: Option<accesskit::HasPopup>,
    run: Box<dyn Fn(&mut App)>,
    ink: &Ink,
) -> Stateful<Div> {
    let surface = ink.surface;
    let patch = crate::a11y::Patch::default();
    let patch = match popup {
        Some(popup) => patch.has_popup(popup),
        None => patch,
    };
    patch.on(crate::a11y::keyboard(
        sans(400, 13.)
            .id(id)
            .control(Role::Button, name)
            .h(px(BAR))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .cursor_pointer()
            .text_color(ink.ink)
            .when(open, |item| item.bg(surface))
            .hover(move |style| style.bg(surface))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                run(cx);
            }),
        ink.ink,
    ))
}

/// That the node in use is reached for again, quietly: one that restarts is back with its next block.
fn away_in_words(reached_for: bool, ink: &Ink, t: ducktape_host::locale::Tongue) -> Option<Div> {
    reached_for.then(|| {
        sans(400, 13.)
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_color(ink.muted)
            .child(words(
                "rail-away",
                t.says("Reconnecting", "다시 연결하는 중"),
            ))
    })
}

fn drag_handle(id: &'static str, titlebar: Option<f32>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .h_full()
        .when(titlebar.is_some(), |strip| {
            strip.on_mouse_down(MouseButton::Left, |event, window, _| {
                match event.click_count {
                    2 => window.titlebar_double_click(),
                    _ => window.start_window_move(),
                }
            })
        })
}

fn accessible_program_name_with_status_and_unread(
    row: &crate::runtime::RailRow,
    badge: i64,
    t: Tongue,
) -> Words {
    let shown = tab_label(row);
    let name = match row.note {
        Some(note) => Words::joined([shown, note.said(t)], " · "),
        None => shown,
    };
    match badge {
        ..=0 => name,
        count => t.says(
            format!("{name}, {count} unread"),
            format!("{name}, 읽지 않음 {count}개"),
        ),
    }
}

impl Chrome {
    fn toggle(&self, menu: Overlay) -> Box<dyn Fn(&mut App)> {
        Box::new(self.overlaying(move |overlays, cx| overlays.toggle(menu, cx)))
    }

    fn network(
        &self,
        bar: &Bar,
        narrow: bool,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Option<AnyElement>) {
        let open = bar.open == Some(Overlay::Network);
        let button = item(
            "network-switcher",
            ducktape_host::locale::says(
                cx,
                format!("Network: {}", bar.network),
                format!("네트워크: {}", bar.network),
            ),
            open,
            Some(accesskit::HasPopup::Menu),
            self.toggle(Overlay::Network),
            ink,
        )
        .aria_expanded(open)
        .child(sans(500, 13.).child(bar.network.clone()))
        .child(div().text_color(ink.muted).child("⌄"));
        (
            button,
            open.then(|| self.network_menu(narrow, ink, window, cx)),
        )
    }

    fn search(&self, shows: Shows, ink: &Ink, t: Tongue) -> Stateful<Div> {
        let chord = chord_label("K");
        let (windows, key) = (self.windows.clone(), self.key);
        item(
            "rail-search",
            t.says("Search", "검색"),
            false,
            Some(accesskit::HasPopup::Dialog),
            Box::new(move |cx| {
                windows.update(cx, |windows, cx| windows.show_spotlight(Some(key), cx))
            }),
            ink,
        )
        .aria_keyshortcuts(chord.clone())
        .when(shows == Shows::Words, |item| {
            item.child(div().text_color(ink.muted).child(t.says("Search", "검색")))
        })
        .child(match shows {
            Shows::Icon => gpui_kit::component::Icon::empty()
                .path("icons/search.svg")
                .size(px(16.))
                .text_color(ink.muted)
                .into_any_element(),
            Shows::Words | Shows::Chord => crate::a11y::said_otherwise(mono(400, 12.))
                .text_color(ink.muted)
                .px(px(5.))
                .py(px(1.))
                .border_1()
                .border_color(ink.line)
                .child(chord)
                .into_any_element(),
        })
    }

    fn bell(
        &self,
        bar: &Bar,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Option<AnyElement>) {
        let unread = bar.unread;
        let open = bar.open == Some(Overlay::Menu(Popover::Notifications));
        let button = item(
            "rail-notifications",
            match unread {
                0 => ducktape_host::locale::says(cx, "Notifications", "알림"),
                count => ducktape_host::locale::says(
                    cx,
                    format!("Notifications, {count} unread"),
                    format!("알림, 읽지 않음 {count}개"),
                ),
            },
            open,
            Some(accesskit::HasPopup::Dialog),
            self.toggle(Overlay::Menu(Popover::Notifications)),
            ink,
        )
        .aria_expanded(open)
        .child(
            div()
                .flex()
                .items_start()
                .child(
                    gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Bell)
                        .size(px(16.))
                        .flex_none()
                        .text_color(ink.muted),
                )
                .when(unread > 0, |bell| {
                    bell.child(
                        crate::a11y::live(
                            mono(500, 9.).id("rail-unread"),
                            Role::Status,
                            accesskit::Live::Polite,
                            Tongue::of(cx).says(
                                match unread {
                                    1 => "1 unread notification".to_owned(),
                                    _ => format!("{unread} unread notifications"),
                                },
                                format!("읽지 않은 알림 {unread}개"),
                            ),
                        )
                        .relative()
                        .top(px(-5.))
                        .ml(px(2.))
                        .min_w(px(14.))
                        .h(px(14.))
                        .line_height(px(14.))
                        .px(px(3.))
                        .flex_none()
                        .whitespace_nowrap()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(ink.ink)
                        .text_color(ink.bg)
                        .child(crate::a11y::said_otherwise(div()).child(match unread {
                            ..=99 => unread.to_string(),
                            _ => "99+".to_owned(),
                        })),
                    )
                }),
        );
        let menu = (self.bell_rows.as_ref()).map(|rows| self.bell_menu(rows, ink, window, cx));
        (button, menu)
    }

    fn node(
        &self,
        bar: &Bar,
        beside: Option<Div>,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Option<AnyElement>) {
        let said = match (bar.connecting, &bar.link) {
            (true, _) => ducktape_host::locale::says(cx, "Node: switching", "노드: 전환 중"),
            (false, Link::Connected) => {
                ducktape_host::locale::says(cx, "Node: in sync", "노드: 동기화됨")
            }
            (false, Link::Reconnecting) => {
                ducktape_host::locale::says(cx, "Node: reconnecting", "노드: 다시 연결하는 중")
            }
            (false, Link::Offline | Link::Disconnected(_)) => {
                ducktape_host::locale::says(cx, "Node: disconnected", "노드: 연결 끊김")
            }
            (false, Link::Down(down)) => {
                let state = ducktape_host::locale::Phrase::each(|tongue| down.state(tongue));
                ducktape_host::locale::says(
                    cx,
                    format!("Node: {}", state.of(Tongue::English).to_lowercase()),
                    format!("노드: {}", state.of(Tongue::Korean)),
                )
            }
        };
        let open = bar.open == Some(Overlay::Menu(Popover::Node));
        let well = {
            let dot = self.dot.clone();
            div().size(px(12.)).flex_shrink_0().relative().child(
                canvas(
                    move |bounds, window, cx| {
                        if *dot.read(cx).get() != Some(bounds) {
                            window.on_next_frame(move |_, cx| {
                                dot.update(cx, |slot, cx| {
                                    slot.set(Some(bounds), cx);
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
        };
        let button = item(
            "rail-connection",
            said,
            open,
            Some(accesskit::HasPopup::Dialog),
            self.toggle(Overlay::Menu(Popover::Node)),
            ink,
        )
        .aria_expanded(open)
        .px(px(12.))
        .child(well)
        .children(beside);
        (button, open.then(|| self.node_menu(ink, window, cx)))
    }

    fn who(
        &self,
        bar: &Bar,
        narrow: bool,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(Stateful<Div>, Option<AnyElement>)> {
        let t = Tongue::of(cx);
        match &bar.standing {
            Standing::Checking => None,
            Standing::SignedOut => Some((
                item(
                    "sign-in",
                    t.says("Sign in", "로그인"),
                    false,
                    None,
                    Box::new(self.on_account(Account::sign_in)),
                    ink,
                )
                .child(div().underline().child(t.says("Sign in", "로그인"))),
                None,
            )),
            Standing::NoAccount => Some((
                item(
                    "rail-account",
                    t.says("Create account", "계정 만들기"),
                    false,
                    None,
                    Box::new(self.on_account(Account::create_account)),
                    ink,
                )
                .child(
                    div()
                        .underline()
                        .child(t.says("Create account", "계정 만들기")),
                ),
                None,
            )),
            Standing::Account(_, name) => {
                let shown = match narrow {
                    true => crate::a11y::said_otherwise(div()).child(screens::initials(name)),
                    false => div().child(name.clone()),
                };
                let open = bar.open == Some(Overlay::Menu(Popover::Account));
                let button = item(
                    "rail-account",
                    t.says(format!("Account: {name}"), format!("계정: {name}")),
                    open,
                    Some(accesskit::HasPopup::Dialog),
                    self.toggle(Overlay::Menu(Popover::Account)),
                    ink,
                )
                .aria_expanded(open)
                .child(shown);
                Some((button, open.then(|| self.account_menu(ink, window, cx))))
            }
        }
    }

    fn gear(&self, ink: &Ink, t: Tongue) -> Stateful<Div> {
        item(
            "settings",
            t.says("Ducktape settings", "Ducktape 설정"),
            false,
            Some(accesskit::HasPopup::Dialog),
            Box::new(self.on_windows(|windows, cx| windows.open_settings(None, cx))),
            ink,
        )
        .px(px(8.))
        .child(
            gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Settings)
                .size(px(16.))
                .text_color(ink.muted),
        )
    }

    fn menu_backdrop(&self, bar: &Bar, window: &Window, cx: &App) -> Option<AnyElement> {
        match bar.open {
            Some(Overlay::Network) => {
                Some(self.backdrop("network-menu", Overlay::Network, window, cx))
            }
            Some(Overlay::Menu(which)) => {
                let id = match which {
                    Popover::Node => "node-status",
                    Popover::Account => "account-menu",
                    Popover::Notifications => "notifications",
                    Popover::Group(_) => "group-menu",
                    Popover::NetworkTile(_) => "network-tile-menu",
                };
                Some(self.backdrop(id, Overlay::Menu(which), window, cx))
            }
            _ => None,
        }
    }

    /// `row`, from which a person can carry `program` to a place on the desk.
    fn carried_from(
        &self,
        program: &str,
        name: Words,
        row: impl IntoElement,
        cx: &App,
    ) -> AnyElement {
        let chain = &self.net.session.read(cx).get().chain;
        match ducklink::mint(chain, program, &[]) {
            Some(link) => lifts(
                SharedString::from(format!("carried/{program}")),
                Load::Address(link.into()),
                name.to_string(),
                row,
            ),
            None => row.into_any_element(),
        }
    }

    fn opening(
        &self,
        row: Stateful<Div>,
        program: &'static str,
        has_window: bool,
        t: Tongue,
    ) -> Stateful<Div> {
        let (click, keys) = (self.window.clone(), self.window.clone());
        let key = panes::keep_key();
        let here = t.says(
            format!("Shift+{key} shows it in place of this window"),
            format!("Shift+{key}를 누르면 이 창 대신 보여 줍니다"),
        );
        let told = has_window.then(|| window_open(t)).into_iter().chain([here]);
        row.aria_description(Words::joined(told, ". "))
            .on_click(move |event: &ClickEvent, window, cx| {
                let _ = click.update(cx, |desk, cx| match event.modifiers().shift {
                    true => desk.pane_message(PaneMessage::Select(program), window, cx),
                    false => desk.open_view(program, window, cx),
                });
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers == Modifiers::shift()
                    && matches!(stroke.key.as_str(), "enter" | "space")
                {
                    cx.stop_propagation();
                    let _ = keys.update(cx, |desk, cx| {
                        desk.pane_message(PaneMessage::Select(program), window, cx)
                    });
                }
            })
    }
}

impl Render for Chrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = StyleRefinement::default;
        let tools = AnyView::from(self.tools.clone());
        if self.in_a_view(cx) {
            return tools.into_any_element();
        }
        if self.alone(cx) {
            return tools.cached(style().size_full()).into_any_element();
        }
        let frame = self.frame.read(cx).get().clone();
        match frame.layout {
            crate::backend::Layout::Headless => {
                tools.cached(style().size_full()).into_any_element()
            }
            crate::backend::Layout::MenuBar => div()
                .size_full()
                .flex()
                .flex_col()
                .child(tools.cached(style().w_full().h(px(BAR)).flex_shrink_0()))
                .child(
                    AnyView::from(self.networks.clone())
                        .cached(style().w(px(NETWORK_RAIL)).flex_1().min_h_0()),
                )
                .into_any_element(),
            crate::backend::Layout::Sidebar => self.sidebar(frame, window, cx),
        }
    }
}

impl Chrome {
    fn tools(
        &mut self,
        drawn: ChromeDrawn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ages = self.words_stand(drawn.menu.as_ref(), window, cx);
        let bar = drawn.bar;
        let ink = Ink::of(ducktape_host::theme::chosen(cx), bar.dark);
        if self.alone(cx) {
            return match bar.open {
                Some(Overlay::Menu(Popover::Account)) => self.account_menu(&ink, window, cx),
                Some(Overlay::Menu(Popover::Notifications)) => match &self.bell_rows {
                    Some(rows) => self.bell_menu(rows, &ink, window, cx),
                    None => div().into_any_element(),
                },
                Some(Overlay::Network) => self.network_menu(false, &ink, window, cx),
                _ => div().into_any_element(),
            };
        }
        if self.in_a_view(cx) {
            return self.header(bar, &ink, window, cx);
        }
        match bar.layout {
            crate::backend::Layout::Sidebar => self.sidebar_foot(bar, &ink, window, cx),
            _ => self.bar(bar, &ink, window, cx),
        }
    }

    fn header(
        &mut self,
        bar: Bar,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let away = away_in_words(
            bar.away == Some(Away::ReachedFor),
            ink,
            ducktape_host::locale::Tongue::of(cx),
        );
        div()
            .id("window-tools")
            .control(Role::Group, Words::as_is("Ducktape"))
            .flex()
            .items_center()
            .flex_shrink_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.menu_backdrop(&bar, window, cx))
            .child(Self::hung(self.network(&bar, true, ink, window, cx)))
            .child(Self::hung(self.bell(&bar, ink, window, cx)))
            .child(Self::hung(self.node(&bar, away, ink, window, cx)))
            .children(self.who(&bar, true, ink, window, cx).map(Self::hung))
            .into_any_element()
    }

    fn bar(
        &mut self,
        bar: Bar,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let made_of = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            bar.network.hash(&mut hasher);
            for row in &bar.tabs.rows {
                (
                    row.program,
                    &row.label,
                    row.note,
                    row.ships,
                    &row.group,
                    row.door,
                )
                    .hash(&mut hasher);
            }
            (bar.tabs.unread, bar.away).hash(&mut hasher);
            bar.standing.hash(&mut hasher);
            hasher.finish()
        };
        let remade = self.bar_made != made_of;
        if remade {
            self.bar_made = made_of;
            self.bar_needs = 0.;
        }
        let width = f32::from(window.viewport_size().width);
        let over = f32::from(self.rail_scroll.max_offset().x);
        if let Some(drawn) = self.bar_drawn
            && !remade
            && over > 0.
            && drawn + over > self.bar_needs
        {
            self.bar_needs = drawn + over;
        }
        let narrow = width < self.bar_needs;
        let drawn = (!narrow).then_some(width);
        if drawn.is_some() && (remade || drawn != self.bar_drawn) {
            let this = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |this, cx| this.tools_moved(cx));
            });
        }
        self.bar_drawn = drawn;

        let stop = self.stop.clone();
        let rows: Vec<&crate::runtime::RailRow> = (bar.tabs.rows.iter())
            .filter(|row| row.ships != crate::runtime::Ships::Nothing)
            .collect();
        let shelf = shelf(&rows);
        let listed: Vec<Row> = shelf.iter().map(Tab::row).collect();
        let active = self
            .rail_cursor
            .into_iter()
            .chain(bar.tabs.focused.map(Row::Program))
            .find_map(|at| shelf.iter().position(|tab| tab.holds(at)))
            .unwrap_or_default();
        let tabs: Vec<AnyElement> = shelf
            .iter()
            .enumerate()
            .map(|(n, tab)| {
                let row = match tab {
                    Tab::Group(group, members) => {
                        let roving = (n == active).then_some(&stop);
                        return self
                            .group_tab(group, members, roving, &bar, narrow, ink, window, cx);
                    }
                    Tab::Program(row) => *row,
                };
                let program = row.program;
                let selected = bar.tabs.focused == Some(program);
                let badge = bar.tabs.badge(program);
                let shown = tab_label(row);
                let name =
                    accessible_program_name_with_status_and_unread(row, badge, Tongue::of(cx));
                let icon = narrow.then(|| folded_icon(row)).flatten();
                let shown: AnyElement = match (narrow, icon) {
                    (false, _) => shown.into_any_element(),
                    (true, Some(icon)) => gpui_kit::component::Icon::empty()
                        .path(icon)
                        .size(px(16.))
                        .into_any_element(),
                    (true, None) => shown
                        .chars()
                        .next()
                        .map(String::from)
                        .unwrap_or_default()
                        .into_any_element(),
                };
                let tip = narrow.then(|| name.clone());
                let has_window = bar.tabs.listed.iter().any(|it| it.program == program);
                let tab = crate::a11y::roving_item(
                    sans(400, 13.).id(SharedString::from(format!(
                        "rail/{}",
                        crate::runtime::slug(program)
                    ))),
                    (n == active).then_some(&stop),
                    ink.ink,
                )
                .control(Role::Tab, name)
                .aria_selected(selected)
                .h(px(BAR))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .cursor_pointer()
                .relative()
                .text_color(ink.ink)
                .when(selected, |tab| tab.bg(ink.surface))
                .when(has_window, |tab| {
                    tab.child(under_the_label(window_open_mark(ink)))
                });
                let tab = self
                    .opening(tab, program, has_window, t)
                    .child(shown)
                    .when_some(tip, |tab, tip| tab.tooltip(ink::tip(tip)))
                    .when(row.note == Some(crate::runtime::Note::Failed), |tab| {
                        tab.child(div().size(px(5.)).rounded_full().bg(ink.danger))
                    })
                    .when(badge > 0, |tab| {
                        tab.child(
                            mono(400, 12.)
                                .text_color(ink.muted)
                                .child(badge.to_string()),
                        )
                    });
                self.carried_from(program, tab_label(row), tab, cx)
            })
            .collect();
        let titlebar = theme::traffic_lights(window);
        let moved = cx.entity().downgrade();
        let network: Vec<AnyElement> = match bar.layout {
            crate::backend::Layout::Headless => vec![
                Self::hung(self.network(&bar, narrow, ink, window, cx)),
                div()
                    .w(px(1.))
                    .h(px(16.))
                    .mx(px(6.))
                    .bg(ink.line)
                    .into_any_element(),
            ],
            _ => Vec::new(),
        };
        let away = away_in_words(bar.away == Some(Away::ReachedFor), ink, t);
        let refused =
            (bar.away == Some(Away::Refused)).then(|| self.refused_in_words(&bar, ink, t));
        let search = match (narrow, width < crate::ui::layout::MIN_WIDTH) {
            (false, _) => Shows::Words,
            (true, false) => Shows::Chord,
            (true, true) => Shows::Icon,
        };
        let programs = match bar.tabs.rows.is_empty() && !bar.tabs.unread {
            true => {
                let none = sans(400, 13.)
                    .px(px(10.))
                    .text_color(ink.muted)
                    .map(|none| match narrow {
                        true => none.min_w_0().truncate(),
                        false => none.flex_shrink_0(),
                    })
                    .child(words(
                        "no-programs",
                        t.says("No programs listed yet", "아직 나열된 프로그램이 없습니다"),
                    ));
                div()
                    .id("rail-none")
                    .min_w_0()
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(&self.rail_scroll)
                    .child(none)
                    .into_any_element()
            }
            false => crate::a11y::roving(
                div()
                    .id("rail-rows")
                    .control(Role::TabList, t.says("Programs", "프로그램")),
                &stop,
                accesskit::Orientation::Horizontal,
                [active, listed.len()],
                move |to, _, cx| {
                    let row = listed[to];
                    let _ = moved.update(cx, |this, cx| {
                        this.rail_cursor = Some(row);
                        this.tools_moved(cx);
                    });
                },
            )
            .min_w_0()
            .flex()
            .overflow_x_scroll()
            .track_scroll(&self.rail_scroll)
            .children(tabs)
            .into_any_element(),
        };
        div()
            .id("menubar")
            .control(
                Role::Navigation,
                t.says("Networks and programs", "네트워크와 프로그램"),
            )
            .h(px(BAR))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(titlebar.unwrap_or(8.)))
            .pr(px(8.))
            .border_b_1()
            .border_color(ink.line)
            .bg(ink.bg)
            .children(self.menu_backdrop(&bar, window, cx))
            .children(network)
            .child(programs)
            .child(drag_handle("menubar-handle", titlebar).min_w(px(8.)))
            .child(self.search(search, ink, t))
            .child(Self::hung(self.bell(&bar, ink, window, cx)))
            .child(Self::hung(self.node(&bar, away, ink, window, cx)))
            .children(refused)
            .children(self.who(&bar, narrow, ink, window, cx).map(Self::hung))
            .child(self.gear(ink, t))
            .into_any_element()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Words,
    Chord,
    Icon,
}

fn window_open(t: Tongue) -> Words {
    t.says("Its window is open", "창이 열려 있음")
}

fn window_open_mark(ink: &Ink) -> Div {
    div()
        .size(px(4.))
        .flex_shrink_0()
        .rounded_full()
        .bg(ink.ink)
}

fn under_the_label(mark: Div) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(4.))
        .flex()
        .justify_center()
        .child(mark)
}

impl Chrome {
    #[allow(
        clippy::too_many_arguments,
        reason = "one tab, its menu and the bar it reads"
    )]
    fn group_tab(
        &self,
        group: &'static str,
        members: &[&crate::runtime::RailRow],
        roving: Option<&FocusHandle>,
        bar: &Bar,
        narrow: bool,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let menu = Overlay::Menu(Popover::Group(group));
        let open = bar.open == Some(menu);
        let badge: i64 = members.iter().map(|row| bar.tabs.badge(row.program)).sum();
        let selected = members
            .iter()
            .any(|row| bar.tabs.focused == Some(row.program));
        let has_window = members
            .iter()
            .any(|row| (bar.tabs.listed.iter()).any(|it| it.program == row.program));
        let filled = selected || open;
        let name = match badge {
            ..=0 => Words::as_is(group),
            count => Tongue::of(cx).says(
                format!("{group}, {count} unread"),
                format!("{group}, 읽지 않음 {count}개"),
            ),
        };
        let shown = match narrow {
            false => group.to_owned(),
            true => group.chars().next().map(String::from).unwrap_or_default(),
        };
        let (surface, muted) = (ink.surface, ink.muted);
        let toggle = self.toggle(menu);
        let tab = crate::a11y::Patch::default()
            .has_popup(accesskit::HasPopup::Menu)
            .on(crate::a11y::roving_item(
                sans(400, 13.).id(SharedString::from(format!(
                    "rail-group/{}",
                    crate::runtime::slug(group)
                ))),
                roving,
                ink.ink,
            )
            .control(Role::Tab, name)
            .aria_selected(selected)
            .aria_expanded(open)
            .h(px(BAR))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .cursor_pointer()
            .relative()
            .text_color(ink.ink)
            .when(filled, |tab| tab.bg(surface))
            .when(has_window, |tab| {
                tab.aria_description(window_open(Tongue::of(cx)))
                    .child(under_the_label(window_open_mark(ink)))
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                toggle(cx);
            }))
            .child(shown)
            .child(div().text_color(muted).child("⌄"))
            .when(badge > 0, |tab| {
                tab.child(mono(400, 12.).text_color(muted).child(badge.to_string()))
            });
        let menu = open.then(|| self.group_menu(group, members, ink, window, cx));
        Self::footed(tab, menu).into_any_element()
    }

    fn group_menu(
        &self,
        group: &'static str,
        members: &[&crate::runtime::RailRow],
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let surface = ink.surface;
        let rows: Vec<_> = members
            .iter()
            .map(|row| {
                let program = row.program;
                let label = tab_label(row);
                let overlays = self.overlays.clone();
                let desk = self.window.clone();
                let name = label.clone();
                let row = crate::a11y::keyboard(
                    sans(400, 14.)
                        .id(SharedString::from(format!(
                            "group-menu/{}",
                            crate::runtime::slug(program)
                        )))
                        .control(Role::MenuItem, label.clone())
                        .h(px(36.))
                        .px(px(16.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(move |style| style.bg(surface))
                        .on_click(move |event: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            overlays.update(cx, |overlays, cx| {
                                overlays.close(Overlay::Menu(Popover::Group(group)), cx)
                            });
                            let _ = desk.update(cx, |desk, cx| match event.modifiers().shift {
                                true => desk.pane_message(PaneMessage::Select(program), window, cx),
                                false => desk.open_view(program, window, cx),
                            });
                        })
                        .child(label),
                    ink.ink,
                );
                self.carried_from(program, name, row, cx)
            })
            .collect();
        let rows = self.menu_rows("group-menu", rows, window, cx).py(px(4.));
        self.hanging(
            "group-menu",
            Role::Menu,
            Words::as_is(group),
            Hang::From(Anchor::TopLeft),
            240.,
            rows,
            ink,
            window,
            cx,
        )
    }
}

enum Tab<'a> {
    Program(&'a crate::runtime::RailRow),
    Group(&'static str, Vec<&'a crate::runtime::RailRow>),
}

impl Tab<'_> {
    fn row(&self) -> Row {
        match self {
            Tab::Program(row) => Row::Program(row.program),
            Tab::Group(group, _) => Row::Group(group),
        }
    }

    fn holds(&self, at: Row) -> bool {
        match (self, at) {
            (Tab::Group(_, members), Row::Program(program)) => {
                members.iter().any(|row| row.program == program)
            }
            _ => self.row() == at,
        }
    }
}

fn shelf<'a>(rows: &[&'a crate::runtime::RailRow]) -> Vec<Tab<'a>> {
    let mut shelf: Vec<Tab<'a>> = Vec::new();
    for &row in rows
        .iter()
        .filter(|row| row.door == crate::runtime::Door::Rail)
    {
        let Some(group) = row.group.as_deref() else {
            shelf.push(Tab::Program(row));
            continue;
        };
        let at = shelf
            .iter()
            .position(|tab| matches!(tab, Tab::Group(name, _) if *name == group));
        match at.map(|at| &mut shelf[at]) {
            Some(Tab::Group(_, members)) => members.push(row),
            _ => shelf.push(Tab::Group(crate::runtime::intern(group), vec![row])),
        }
    }
    shelf
}

fn folded_icon(row: &crate::runtime::RailRow) -> Option<SharedString> {
    (!row.icon.is_empty()).then(|| row.icon.clone().into())
}

pub(in crate::shell) fn tab_label(row: &crate::runtime::RailRow) -> Words {
    Words::as_is(match row.ships {
        crate::runtime::Ships::View => row.label.clone(),
        _ => screens::prettify(&row.label),
    })
}

#[cfg(test)]
mod tests {
    use crate::runtime::RailRow;

    #[test]
    fn a_group_is_one_tab_where_its_first_view_stood() {
        let row = |program: &'static str, group: Option<&str>| RailRow {
            program,
            label: program.into(),
            icon: String::new(),
            tint: view_wire::manifest::Tint::None,
            group: group.map(Into::into),
            description: String::new(),
            note: None,
            ships: crate::runtime::Ships::View,
            prep: crate::runtime::Prep::Settled,
            door: crate::runtime::Door::Rail,
        };
        let doorless = RailRow {
            door: crate::runtime::Door::LinksOnly,
            ..row("conversations", None)
        };
        let rows = [
            row("chat", None),
            row("valset", Some("Monitor")),
            doorless,
            row("forge", None),
            row("compute", Some("Monitor")),
        ];
        let rows: Vec<&RailRow> = rows.iter().collect();
        let shelf = super::shelf(&rows);
        let drawn: Vec<(&str, Vec<&str>)> = shelf
            .iter()
            .map(|tab| match tab {
                super::Tab::Program(row) => (row.program, Vec::new()),
                super::Tab::Group(group, members) => {
                    (*group, members.iter().map(|it| it.program).collect())
                }
            })
            .collect();
        assert_eq!(
            drawn,
            vec![
                ("chat", vec![]),
                ("Monitor", vec!["valset", "compute"]),
                ("forge", vec![]),
            ]
        );
        assert!(
            shelf[1].holds(super::Row::Program("compute")),
            "a focused view of the group lights its tab"
        );
        assert!(!shelf[1].holds(super::Row::Program("chat")));
    }

    #[test]
    fn a_folded_tab_is_the_icon_its_row_names_or_its_initial() {
        let drawn = |icon: &str| {
            let row = RailRow {
                program: "folded-tab",
                label: "Folded".into(),
                icon: icon.into(),
                tint: view_wire::manifest::Tint::None,
                group: None,
                description: String::new(),
                note: None,
                ships: crate::runtime::Ships::View,
                prep: crate::runtime::Prep::Settled,
                door: crate::runtime::Door::Rail,
            };
            super::folded_icon(&row)
        };
        let hammer = "icons/hammer.svg";
        assert_eq!(drawn(hammer), Some(hammer.into()));
        assert_eq!(drawn(""), None);
    }
}
