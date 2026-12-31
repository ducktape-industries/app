//! The console's chrome: the sidebar down the window's left (`sidebar.rs`: the network's
//! name, Search, the `sidebar` program's view, then the bell, the node's breath, who is
//! signed in, and Settings along its foot), or, where that has no room or no program to
//! show (`layouts::drawn`), a bar across the top (the programs as tabs, Search (⌘K), then
//! the same buttons); and the menus
//! hanging from its buttons (`menus.rs`, `bell.rs`), and the network’s own page opened by its name. In the Headless layout a
//! pop-out's header carries the bell, the node's status and the account
//! (`header`), their menus hanging in that window. `Chrome` itself is thin
//! and uncached: it lays out its parts (`part.rs`), each a cached view over
//! a slice of its own, so what moves draws the one part that shows it, and
//! the sidebar program's view wakes its slot alone. The node's dot (`StatusDot`) is a view of its own
//! in its button. What is placed
//! against the chrome reads where it sits off `chrome_inset`. Beside either the network rail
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
    Account, Away, Bar, ChromeDrawn, ChromeFrame, Derived, Entities, HeadDrawn, MenuStates, Net,
    NetworksDrawn, Observed, Overlay, Overlays, Popover, Prefs, SeatSlot, Session, SettingsPage,
    Slice, Stands, WindowEntities, Windows,
};
use super::super::ink::{self, BODY, Copies, Ink, SECONDARY, mono, sans, words};
use super::super::layouts::DrawnLayout;
use super::super::{PaneMessage, WindowKey, WindowRoot, panes, screens, shortcuts, theme};
use super::{StatusDot, hung};
use crate::a11y::Control as _;
use crate::render::pointer::{Load, lifts};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion;
use ducktape_host::render::Landing;
use ducktape_host::runtime::Seat;
use ducktape_host::session::{End, Link, Silence, Standing};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

mod bell;
mod fitted;
mod menus;
mod network_rail;
mod part;
mod refused;
mod sidebar;

use fitted::Fitted;
use part::Part;
use refused::SteppedOut;

pub(in crate::shell) use network_rail::NETWORK_RAIL;
pub(super) use network_rail::worn_at;

pub(in crate::shell) const BAR: f32 = 36.;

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

pub(in crate::shell) fn chrome_inset(layout: DrawnLayout, sidebar: f32) -> Inset {
    match layout {
        DrawnLayout::Bar => Inset {
            top: BAR,
            left: NETWORK_RAIL,
            menus: BAR,
            alone: false,
        },
        DrawnLayout::Headless => Inset {
            top: 0.,
            left: 0.,
            menus: SIDEBAR_FOOTER_HEIGHT,
            alone: false,
        },
        DrawnLayout::Sidebar => Inset {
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
    sidebar: Entity<SeatSlot>,
    bell: Entity<SeatSlot>,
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
    overlays: Entity<Overlays>,
    stands: Stands,
    landing: Landing,
    prefs: Entity<Slice<Prefs>>,
    dot: Entity<StatusDot>,
    pub(in crate::shell) menu: FocusHandle,
    stop: FocusHandle,
    /// The keys' handle of each network's tile, by its node.
    tiles: std::collections::HashMap<String, FocusHandle>,
    rail_cursor: Option<Row>,
    rail_scroll: ScrollHandle,
    sidebar_held: Option<(f32, f32)>,
    slot_seat: Option<(u64, Observed<Seat>)>,
    /// On the way to whatever in the slot has the keys (`slot_met`).
    slot_keys: FocusHandle,
    slot_has_the_keys: bool,
    ages: Option<Task<()>>,
    /// The view the open bell shows, which may move the keys while it does.
    bell_seat: Option<Entity<Seat>>,
    /// On the way to whatever under the bell has the keys.
    bell_keys: FocusHandle,
    stepped_out: Option<SteppedOut>,
    silence_note: Option<bool>,
    was_away: bool,
    reached_again: Option<rt::time::Instant>,
    _subscriptions: [Subscription; 7],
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
        let (session, account, prefs) =
            (app.session.clone(), app.account.clone(), app.prefs.clone());
        let (stop, menu) = (cx.focus_handle().tab_stop(true), cx.focus_handle());
        let slot_keys = cx.focus_handle();
        let subscriptions = [
            cx.on_blur(&stop, window, |this, _, cx| {
                if this.rail_cursor.take().is_some() {
                    this.tools_moved(cx);
                }
            }),
            cx.on_focus_out(&menu, window, |this, _, window, cx| {
                this.keys_left(window, cx)
            }),
            cx.on_focus_in(&slot_keys, window, |this, _, cx| this.slot_met(true, cx)),
            cx.on_focus_out(&slot_keys, window, |this, _, _, cx| {
                this.slot_met(false, cx)
            }),
            cx.observe(&own.overlays, |this, _, cx| this.slot_keys_follow(cx)),
            cx.observe(&own.chrome, |this, _, cx| this.bell_keys_follow(cx)),
            cx.observe(&own.frame, |this, _, cx| {
                this.mark_follows(cx);
                this.silence_follows(cx);
                this.slot_follows(cx);
            }),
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
            bell: own.bell.clone(),
            net: own.net.clone(),
            session,
            account,
            overlays: own.overlays.clone(),
            stands: own.stands.clone(),
            landing: own.landing.clone(),
            prefs,
            dot: cx.new(|cx| StatusDot::new(key, own, cx)),
            windows: app.windows,
            menu,
            stop,
            rail_cursor: None,
            tiles: Default::default(),
            rail_scroll: ScrollHandle::default(),
            sidebar_held: None,
            slot_seat: None,
            slot_keys,
            slot_has_the_keys: false,
            ages: None,
            bell_seat: None,
            bell_keys: cx.focus_handle(),
            stepped_out: None,
            silence_note: None,
            was_away: false,
            reached_again: None,
            _subscriptions: subscriptions,
        };
        this.bell_keys_follow(cx);
        this.slot_follows(cx);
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
            _ => None,
        }?;
        let stand = std::time::Duration::from_secs(stand.unsigned_abs());
        Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(stand).await;
            let _ = this.update(cx, |this, cx| this.tools_moved(cx));
        }))
    }

    fn on_windows(
        &self,
        call: impl Fn(&mut Windows, &mut Context<Windows>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let windows = self.windows.clone();
        move |cx| windows.update(cx, |windows, cx| call(windows, cx))
    }

    /// "Add a device" opened anew over the desk, in place of the menu that asks for it.
    fn adds_a_device(&self) -> impl Fn(&mut App) + 'static {
        let open = self.overlaying(|overlays, cx| overlays.open(Overlay::Approve, cx));
        let forget = self.on_account(Account::approve_open);
        move |cx: &mut App| {
            open(cx);
            forget(cx);
        }
    }

    fn about_network(&self) -> impl Fn(&mut App) + 'static {
        let net = self.net.clone();
        self.on_windows(move |windows, cx| {
            let page = net.rail.read(cx).placed().network_page().cloned();
            match page {
                Some(page) => windows.open_place(page.program, page.row.route.as_deref(), &net, cx),
                None => windows.open_settings(Some(SettingsPage::Networks), cx),
            }
        })
    }

    fn shows_the_end(&self) -> impl Fn(&mut App) + 'static {
        let window = self.window.clone();
        move |cx| {
            let _ = window.update(cx, |root, cx| root.shows_the_end(cx));
        }
    }

    pub(super) fn rail_alone(&self) -> impl IntoElement + use<> {
        let style = StyleRefinement::default();
        AnyView::from(self.networks.clone())
            .cached(style.w(px(NETWORK_RAIL)).h_full().flex_shrink_0())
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

    fn is_the_control_center(&self, cx: &App) -> bool {
        let layout = self.drawn.read(cx).get().bar.layout;
        self.kind == crate::shell::WindowKind::Console && layout == DrawnLayout::Headless
    }

    fn alone(&self, _: &App) -> bool {
        matches!(self.kind, crate::shell::WindowKind::Dialog(_))
    }

    fn alone_card(
        &self,
        id: &'static str,
        name: Words,
        body: impl IntoElement,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reads = div()
            .id(SharedString::from(format!("{id}-body")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(body);
        let reads = crate::a11y::scrolls(reads, Role::Group, name.clone(), ink.ink);
        let card = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .control(Role::Dialog, name)
            .track_focus(&self.menu)
            .capture_key_down(cx.listener(Self::arrows_walk_the_menu))
            .size_full()
            .flex()
            .flex_col()
            .bg(ink.bg)
            .text_color(ink.ink)
            .child(reads);
        crate::a11y::modal(card).into_any_element()
    }

    fn in_a_view(&self, _: &App) -> bool {
        matches!(self.kind, crate::shell::WindowKind::View(_))
    }

    fn menus_rise(&self, cx: &App) -> bool {
        match self.drawn.read(cx).get().bar.layout {
            DrawnLayout::Bar => false,
            DrawnLayout::Sidebar => true,
            DrawnLayout::Headless => self.is_the_control_center(cx),
        }
    }

    fn menu_room(&self, window: &Window, cx: &App) -> f32 {
        let clear = match self.menus_rise(cx) {
            true => 4. + BAR + 4.,
            false => 8.,
        };
        f32::from(window.viewport_size().height)
            - self.inset(window, cx).menus
            - clear
            - 2. * hung::EDGE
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

    fn arrows_walk_the_menu(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(down) = hung::arrow(event) else {
            return;
        };
        if self.bell_keys.contains_focused(window, cx) {
            return;
        }
        hung::walk(&self.menu, down, window, cx);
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
        let card = hung::card(id, role, name, width, body, ink, window);
        let arrows = cx.listener(Self::arrows_walk_the_menu);
        let chrome = cx.weak_entity();
        let corner = hung::corner(&self.menu, arrows, move |window, cx| {
            _ = chrome.update(cx, |chrome, cx| chrome.keys_left(window, cx));
        });
        let (anchor, corner) = match (self.menus_rise(cx), hang) {
            (_, Hang::Beside) => (Anchor::TopLeft, corner.top_0().right(px(-5.))),
            (false, Hang::From(Anchor::TopLeft)) => {
                (Anchor::TopLeft, corner.bottom(px(-5.)).left_0())
            }
            (false, Hang::From(anchor)) => (anchor, corner.bottom(px(-5.)).right_0()),
            (true, Hang::From(Anchor::TopLeft)) => (Anchor::TopLeft, corner.top_0().right(px(-5.))),
            (true, Hang::From(_)) => (Anchor::BottomLeft, corner.top(px(-5.)).left_0()),
        };
        hung::hang(corner, anchor, card)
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
        let (id, name) = (which.id(), which.name(t));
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
        sans(400, BODY)
            .id(id)
            .control(Role::MenuItem, name)
            .min_h(px(36.))
            .px(px(16.))
            .py(px(6.))
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(move |style| style.bg(surface))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                run(cx)
            })
            .child(div().min_w_0().child(shown)),
        ink.ink,
    )
}

/// A menu's row that copies `text`, and says in its own place for a moment that it did, or could not.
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
        let failed = copies.word(cx).text_color(self.ink.danger);
        let rests = div().child(self.label.clone());
        let shown = copies.mark(copies.word(cx), failed, rests, cx);
        let text = self.text;
        let run = move |cx: &mut App| crate::shell::spoken::copy(&copies, text.clone(), cx);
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
        sans(400, BODY)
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

/// Why the node in use is away while it is reached for again, quietly: one that restarts is back with its next block.
fn away_in_words(said: Option<Words>, ink: &Ink, t: Tongue) -> Div {
    let said = said.unwrap_or_else(|| say!(t, reconnecting));
    sans(400, SECONDARY)
        .text_color(ink.muted)
        .child(words("rail-away", said))
}

/// [`away_in_words`] beside the dot, since when too where there is room for it.
fn away_beside(bar: &Bar, narrow: bool, ink: &Ink, t: Tongue) -> Option<Div> {
    if bar.ended.is_some() {
        let ended = away_in_words(Some(End::title(&bar.network, t)), ink, t);
        return Some(ended.flex_shrink_0().whitespace_nowrap());
    }
    let said = match (reached_for(bar)?, narrow) {
        (Link::Down(down), _) => Some(down.state(t)),
        (link, true) => link.silence()?.caption(&bar.network, t),
        (link, false) => link.silence()?.caption_in_full(&bar.network, t),
    };
    let beside = away_in_words(said, ink, t);
    Some(beside.flex_shrink_0().whitespace_nowrap())
}

fn reached_for(bar: &Bar) -> Option<&Link> {
    (bar.away == Some(Away::ReachedFor)).then_some(&bar.link)
}

/// Why the node in use is away, and what comes next, while it is reached for again; or who ended its network.
fn why_it_is_reached_for(bar: &Bar, t: Tongue) -> Option<Words> {
    if let Some(end) = &bar.ended {
        return Some(end.says(t));
    }
    match reached_for(bar)? {
        Link::Down(down) => Some(down.says(&bar.network, t).1),
        link => {
            let silence = link.silence()?;
            let said = silence.caption_in_full(&bar.network, t)?;
            let said = Words::joined([said, silence.why(&bar.network, t)?], ". ");
            Some(Words::joined([said, Silence::meanwhile(t)], " "))
        }
    }
}

fn accessible_program_name_with_status_and_unread(
    row: &crate::runtime::RailRow,
    badge: i64,
    t: Tongue,
) -> Words {
    let shown = row.label.said(t);
    let name = match row.note {
        Some(note) => Words::joined([shown, note.said(t)], " · "),
        None => shown,
    };
    match badge {
        ..=0 => name,
        count => say!(t, name_count_unread, name, count = count.unsigned_abs()),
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
            say!(Tongue::of(cx), network_network, network = bar.network),
            open,
            Some(accesskit::HasPopup::Dialog),
            self.toggle(Overlay::Network),
            ink,
        )
        .aria_expanded(open)
        .child(sans(500, BODY).child(bar.network.clone()))
        .child(div().text_color(ink.muted).child("⌄"));
        (
            button,
            open.then(|| self.network_menu(narrow, ink, window, cx)),
        )
    }

    fn search(&self, shows: Shows, ink: &Ink, cx: &App) -> Stateful<Div> {
        let t = Tongue::of(cx);
        let chord = shortcuts::label(shortcuts::Does::Search, cx);
        let (windows, key) = (self.windows.clone(), self.key);
        item(
            "rail-search",
            say!(t, search),
            false,
            Some(accesskit::HasPopup::Dialog),
            Box::new(move |cx| {
                windows.update(cx, |windows, cx| windows.show_spotlight(Some(key), cx))
            }),
            ink,
        )
        .when_some(chord.clone(), |item, chord| item.aria_keyshortcuts(chord))
        .when(shows == Shows::Words, |item| {
            item.child(div().text_color(ink.muted).child(say!(t, search)))
        })
        .child(match chord.filter(|_| shows != Shows::Icon) {
            None => gpui_kit::component::Icon::empty()
                .path("icons/search.svg")
                .size(px(16.))
                .text_color(ink.muted)
                .into_any_element(),
            Some(chord) => crate::a11y::said_otherwise(mono(400, SECONDARY))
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
                0 => say!(Tongue::of(cx), notifications),
                count => say!(Tongue::of(cx), notifications_count_unread, count),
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
                            mono(500, SECONDARY).id("rail-unread"),
                            Role::Status,
                            accesskit::Live::Polite,
                            say!(Tongue::of(cx), unread_notifications, unread),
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
        self.bell_is_measured(window, cx);
        let menu = open.then(|| self.bell_menu(ink, window, cx));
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
        let said = match (bar.switching, &bar.link) {
            (true, _) => say!(Tongue::of(cx), node_switching),
            (false, Link::Unheard) => {
                let t = Tongue::of(cx);
                say!(t, node_is, state = say!(t, connecting))
            }
            (false, Link::Connected) => {
                say!(Tongue::of(cx), node_in_sync)
            }
            (false, Link::Away(silence)) => {
                let t = Tongue::of(cx);
                (silence.caption(&bar.network, t)).map_or_else(
                    || say!(t, node_reconnecting),
                    |state| say!(t, node_is, state),
                )
            }
            (false, Link::Disconnected(_) | Link::Unled(_)) => {
                say!(Tongue::of(cx), node_disconnected)
            }
            (false, Link::Down(down)) => {
                let t = Tongue::of(cx);
                say!(t, node_is, state = down.state(t))
            }
        };
        let why = why_it_is_reached_for(bar, Tongue::of(cx));
        let open = bar.open == Some(Overlay::Menu(Popover::Node));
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
        .when_some(why, |button, why| {
            (button.aria_description(why.clone())).tooltip(ink::tip(why))
        })
        .child(StatusDot::in_its_well(&self.dot))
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
            Standing::ReadsOnly => Some((
                sans(400, BODY)
                    .id("reads-only")
                    .h(px(BAR))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .text_color(ink.muted)
                    .child(words(
                        "reads-only/said",
                        ducktape_host::session::READ_ONLY.said(t),
                    )),
                None,
            )),
            Standing::SignedOut => Some((
                item(
                    "sign-in",
                    say!(t, sign_in),
                    false,
                    None,
                    Box::new(self.on_account(Account::sign_in)),
                    ink,
                )
                .child(div().underline().child(say!(t, sign_in))),
                None,
            )),
            Standing::NoAccount => Some((
                item(
                    "rail-account",
                    say!(t, create_account),
                    false,
                    None,
                    Box::new(self.on_account(Account::create_account)),
                    ink,
                )
                .child(div().underline().child(say!(t, create_account))),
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
                    say!(t, account_with_its_name, name),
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
            say!(t, ducktape_settings),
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
                Some(self.backdrop(which.id(), Overlay::Menu(which), window, cx))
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
        let here = say!(t, shift_key_shows_it_in, key);
        let told = has_window.then(|| window_open(t)).into_iter().chain([here]);
        row.aria_description(Words::joined(told, ". "))
            .on_click(move |event: &ClickEvent, window, cx| {
                let asked = asked_by(event, program, cx);
                let _ = click.update(cx, |desk, cx| desk.pane_message(asked, window, cx));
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

/// Where a press on a program's name opens it, by the keys held at it.
fn asked_by(press: &ClickEvent, program: &'static str, cx: &App) -> PaneMessage {
    let held = press.modifiers();
    match (held.secondary(cx), held.shift) {
        (_, true) => PaneMessage::Select(program),
        (true, false) => PaneMessage::Aside(program),
        (false, false) => PaneMessage::Open(program),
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
            DrawnLayout::Bar => div()
                .size_full()
                .flex()
                .flex_col()
                .child(tools.cached(style().w_full().h(px(BAR)).flex_shrink_0()))
                .child(
                    AnyView::from(self.networks.clone())
                        .cached(style().w(px(NETWORK_RAIL)).flex_1().min_h_0()),
                )
                .into_any_element(),
            DrawnLayout::Sidebar | DrawnLayout::Headless => self.sidebar(frame, window, cx),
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
                Some(Overlay::Network) => self.network_menu(false, &ink, window, cx),
                _ => div().into_any_element(),
            };
        }
        if self.in_a_view(cx) {
            return self.header(bar, &ink, window, cx);
        }
        match bar.layout {
            DrawnLayout::Sidebar | DrawnLayout::Headless => {
                self.sidebar_foot(bar, &ink, window, cx)
            }
            DrawnLayout::Bar => Fitted::new(cx.weak_entity(), bar).into_any_element(),
        }
    }

    fn header(
        &mut self,
        bar: Bar,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let away = away_beside(&bar, true, ink, Tongue::of(cx));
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
        &self,
        bar: &Bar,
        narrow: bool,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let width = window.viewport_size().width;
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
                            .group_tab(group, members, roving, bar, narrow, ink, window, cx);
                    }
                    Tab::Program(row) => *row,
                };
                let program = row.program;
                let selected = bar.tabs.focused == Some(program);
                let badge = bar.tabs.badge(program);
                let shown = row.label.said(t);
                let name = accessible_program_name_with_status_and_unread(row, badge, t);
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
                    sans(400, BODY).id(SharedString::from(format!(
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
                            mono(400, SECONDARY)
                                .text_color(ink.muted)
                                .child(badge.to_string()),
                        )
                    });
                self.carried_from(program, row.label.said(t), tab, cx)
            })
            .collect();
        let titlebar = theme::traffic_lights(window);
        let moved = cx.entity().downgrade();
        let away = away_beside(bar, narrow, ink, t);
        let refused = (bar.away == Some(Away::Refused)).then(|| self.refused_in_words(bar, ink, t));
        let search = match (narrow, width < px(crate::ui::layout::MIN_WIDTH)) {
            (false, _) => Shows::Words,
            (true, false) => Shows::Chord,
            (true, true) => Shows::Icon,
        };
        let programs = match bar.tabs.rows.is_empty() && !bar.tabs.unread {
            true => {
                let none = sans(400, SECONDARY)
                    .px(px(10.))
                    .text_color(ink.muted)
                    .map(|none| match narrow {
                        true => none.min_w_0().truncate(),
                        false => none.flex_shrink_0(),
                    })
                    .child(words("no-programs", say!(t, no_programs_listed_yet)));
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
                    .control(Role::TabList, say!(t, programs)),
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
            .id("bar")
            .control(Role::Navigation, say!(t, networks_and_programs))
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
            .children(self.menu_backdrop(bar, window, cx))
            .child(programs)
            .child(div().flex_1().h_full().min_w(px(8.)))
            .child(self.search(search, ink, cx))
            .child(Self::hung(self.bell(bar, ink, window, cx)))
            .child(Self::hung(self.node(bar, away, ink, window, cx)))
            .children(refused)
            .children(self.who(bar, narrow, ink, window, cx).map(Self::hung))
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
    say!(t, its_window_is_open)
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
        let t = Tongue::of(cx);
        let said = crate::runtime::group_said(members, t);
        let shown = match narrow {
            false => said.to_string(),
            true => said.chars().next().map(String::from).unwrap_or_default(),
        };
        let name = match badge {
            ..=0 => said,
            count => say!(
                t,
                group_count_unread,
                group = said,
                count = count.unsigned_abs()
            ),
        };
        let (surface, muted) = (ink.surface, ink.muted);
        let toggle = self.toggle(menu);
        let tab = crate::a11y::Patch::default()
            .has_popup(accesskit::HasPopup::Menu)
            .on(crate::a11y::roving_item(
                sans(400, BODY).id(SharedString::from(format!(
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
                tab.child(
                    mono(400, SECONDARY)
                        .text_color(muted)
                        .child(badge.to_string()),
                )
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
        let (surface, t) = (ink.surface, Tongue::of(cx));
        let rows: Vec<_> = members
            .iter()
            .map(|row| {
                let program = row.program;
                let label = row.label.said(t);
                let overlays = self.overlays.clone();
                let desk = self.window.clone();
                let name = label.clone();
                let row = crate::a11y::keyboard(
                    sans(400, BODY)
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
                            let asked = asked_by(event, program, cx);
                            let _ =
                                desk.update(cx, |desk, cx| desk.pane_message(asked, window, cx));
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
            crate::runtime::group_said(members, t),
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
        let Some(group) = row.group_name() else {
            shelf.push(Tab::Program(row));
            continue;
        };
        let at = shelf
            .iter()
            .position(|tab| matches!(tab, Tab::Group(name, _) if *name == group.as_str()));
        match at.map(|at| &mut shelf[at]) {
            Some(Tab::Group(_, members)) => members.push(row),
            _ => shelf.push(Tab::Group(crate::runtime::intern(&group), vec![row])),
        }
    }
    shelf
}

fn folded_icon(row: &crate::runtime::RailRow) -> Option<SharedString> {
    (!row.icon.is_empty()).then(|| row.icon.clone().into())
}

#[cfg(test)]
mod tests {
    use crate::runtime::RailRow;
    use ducktape_host::locale::Phrase;

    #[test]
    fn a_group_is_one_tab_where_its_first_view_stood() {
        let row = |program: &'static str, group: Option<&str>| RailRow {
            program,
            label: Phrase::as_is(program),
            icon: String::new(),
            tint: view_wire::manifest::Tint::None,
            group: group.map(|group| Phrase::as_is(group.to_owned())),
            description: Phrase::default(),
            places: Vec::new(),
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
                label: Phrase::as_is("Folded"),
                icon: icon.into(),
                tint: view_wire::manifest::Tint::None,
                group: None,
                description: Phrase::default(),
                places: Vec::new(),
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
