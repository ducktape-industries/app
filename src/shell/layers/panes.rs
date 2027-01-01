//! One window's panes, drawn. `PaneLayer` keeps a `PaneView` per pane its
//! `Desk` holds, hands the keys to the one in front, draws the lines between
//! the places of a split desk and follows the one a person has hold of
//! (`pane_drag.rs`), and says what stands over the desk. A `PaneView` draws a pane's
//! strip (`Strip`: its title bar and, while its view asks to notify, the
//! permission bar) and its body (a seat's tree, an empty window's finder or
//! Help); both are cached views of their own. A title bar on the desk is the
//! window's name, or the tabs of all the pane can turn to where that is more
//! than one (`panes/tabs.rs`), with what else is done with the window in one
//! menu (`panes/menus.rs`); `PaneAction` says which buttons it has. Neither layer nor pane view
//! is cached: an uncached parent lets the cached views inside it hit (P6),
//! so a seat's tree draws again only when its seat moves, and a strip only
//! when what it shows does. A bare desk is its words (`EmptyPane`) and the
//! figure over their well, each cached on its own. While the network's
//! programs could not be read, the panes that show one are left out and the
//! desk stands the network's mark in their place, over why; the desk keeps them,
//! so they are back once a read lists them.
//!
//! gpui keeps an element's state (a selection, where a box is scrolled to, a
//! view drawn already) under the ids that lead to it, so a pane's own ids are
//! the same wherever it stands. Its place among the others, `pane/N`, is what
//! it and what its strip holds are known by to a reader and the door
//! (`Control::control_known_as`): a window opened or closed beside it takes
//! nothing of it.
//!
//! Where panes sit and which has the keys is the window's `Desk`
//! (`ui::layout`); this file draws it and sends `PaneMessage`s through
//! the window (`WindowRoot::pane_message`).

use super::super::entities::{
    Derived, Desk, Entities, HelpDrawn, Notifications, Observed, Overlay, Overlays, PaneDrawn,
    Panes, Popover, Prefs, Raised, Seats, Slice, Stands, StripDrawn, WindowEntities, Windows,
};
use super::super::ink::{self, Copies, Ink};
use super::super::shortcuts::{self, Does};
use super::super::text_size::Step;
use super::super::{PaneMessage, WindowKey, WindowKind, WindowRoot, layout, pane_drag, theme};
use super::carried::Page;
use super::{EmptyPane, HaloLogPane, HelpPane, MemoryPane, OverlayLayer};
use crate::a11y::Control as _;
use crate::render::pointer::{Load, lifts};
use crate::runtime::{Seat, Standin};
use crate::ui::layout::Content;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::Wait;
use ducktape_host::session::TextSize;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::ops::Range;

mod kept;
mod menus;
mod tabs;

pub(in crate::shell) use layout::{STRIP, TITLE};
pub(in crate::shell) use tabs::{Rows, tabs_fitting};
const BUTTON: f32 = 28.;
const GAP: f32 = 8.;

pub(in crate::shell) fn view_body(
    on_desk: bool,
    layout: &layout::Layout,
    index: usize,
) -> Option<(f32, f32)> {
    let desk = (layout.desk).map(|(width, height)| (width, height - layout.over));
    match on_desk {
        true => (layout.room(index)).map(|room| (room.w, (room.h - STRIP).max(0.))),
        false => desk.map(|(width, height)| (width, height - TITLE)),
    }
}

/// What a strip on the desk keeps clear at its ends: its first tab begins at the pane's edge.
fn sides(shown: &StripDrawn) -> (f32, f32) {
    let left = match (shown.tabs.is_empty(), shown.leads_back) {
        (true, _) => 16.,
        (false, true) => 4.,
        (false, false) => 0.,
    };
    (left, 4.)
}

fn strip_height(on_desk: bool) -> f32 {
    match on_desk {
        true => STRIP,
        false => TITLE,
    }
}

struct Drawn {
    layout: layout::Layout,
    had_the_keys_on_its_tabs: Option<u64>,
}

pub(in crate::shell) struct PaneLayer {
    pub(in crate::shell) app: Entities,
    pub(in crate::shell) key: WindowKey,
    pub(in crate::shell) kind: WindowKind,
    pub(in crate::shell) desk: Entity<Desk>,
    pub(in crate::shell) overlays: Entity<Overlays>,
    seats: Entity<Seats>,
    panes: Entity<Panes>,
    help: Entity<Derived<HelpDrawn>>,
    dark: Entity<Derived<bool>>,
    unread: bool,
    stands: Stands,
    pub(in crate::shell) window: WeakEntity<WindowRoot>,
    empty_desk: Entity<EmptyPane>,
    views: HashMap<u64, Entity<PaneView>>,
    pub(in crate::shell) pane_keys: HashMap<u64, (FocusHandle, Option<FocusHandle>)>,
    pub(in crate::shell) panes_moved: bool,
    front: Option<u64>,
    menu: Option<FocusHandle>,
    rows: Rows,
    pub(in crate::shell) line: Option<pane_drag::HeldLine>,
    page: Page,
    kept: kept::Kept,
    _subscriptions: [Subscription; 5],
}

impl EventEmitter<Drawn> for PaneLayer {}

impl PaneLayer {
    #[allow(clippy::too_many_arguments, reason = "one layer, one window")]
    pub(in crate::shell) fn new(
        app: Entities,
        key: WindowKey,
        kind: WindowKind,
        own: WindowEntities,
        (root, menu): (FocusHandle, Option<FocusHandle>),
        desk_window: WeakEntity<WindowRoot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let WindowEntities {
            desk,
            overlays,
            panes,
            help,
            dark,
            stands,
            ..
        } = own;
        let seats = app.seats.clone();
        let empty_desk = cx.new(|cx| EmptyPane::desk(&app, key, kind, root, window, cx));
        let subscriptions = [
            cx.observe_in(&desk, window, |this, _, window, cx| {
                this.reconcile(window, cx)
            }),
            cx.observe_in(&seats, window, |this, _, window, cx| {
                this.reconcile(window, cx)
            }),
            cx.observe_in(&overlays, window, |this, _, window, cx| {
                this.reconcile(window, cx)
            }),
            cx.subscribe(&app.windows, |this, _, raised: &Raised, _| {
                if (raised.window == this.key) & raised.lay_behind {
                    this.kept.stood_unseen();
                }
            }),
            cx.subscribe_in(
                &cx.entity(),
                window,
                |this, _, drawn: &Drawn, window, cx| this.drawn(drawn, window, cx),
            ),
        ];
        let mut this = Self {
            app,
            key,
            kind,
            desk,
            overlays,
            seats,
            panes,
            help,
            dark,
            unread: false,
            stands,
            window: desk_window,
            empty_desk,
            views: HashMap::new(),
            pane_keys: HashMap::new(),
            panes_moved: false,
            front: None,
            menu,
            rows: Rows::default(),
            line: None,
            page: Page::default(),
            kept: kept::Kept::default(),
            _subscriptions: subscriptions,
        };
        this.reconcile(window, cx);
        this
    }

    pub(in crate::shell) fn layout(&self, cx: &App) -> layout::Layout {
        self.desk.read(cx).get().clone()
    }

    /// Where its page begins in the window, and where its strips drew their tabs.
    pub(super) fn for_what_is_carried(&self) -> (Page, Rows) {
        (self.page.clone(), self.rows.clone())
    }

    fn reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.layout(cx);
        let here = |instance: &u64| layout.panes.iter().any(|pane| pane.instance == *instance);
        self.pane_keys.retain(|instance, _| here(instance));
        self.rows.keep(here);
        let views_before = self.views.len();
        self.views.retain(|instance, _| here(instance));
        let unread_before = std::mem::replace(&mut self.unread, layout.unread());
        let mut views_moved =
            (views_before != self.views.len()) | (unread_before != layout.unread());
        let desk_keys = self.overlays.read(cx).get().is_none();
        for (index, pane) in layout.panes.iter().enumerate() {
            let seat = self.seats.read(cx).seat(pane.instance);
            if let Some(seat) = &seat {
                let keys_free = desk_keys && layout.front() == Some(index);
                let comes_to_the_front = keys_free && self.front != Some(pane.instance);
                seat.update(cx, |seat, cx| {
                    seat.set_keys_free(keys_free, cx);
                    if comes_to_the_front {
                        seat.keep_keys_for_its_start(window, cx);
                    }
                });
            }
            match self.views.get(&pane.instance) {
                Some(view) if view.read(cx).body.gives_way_to(seat.as_ref(), pane) => {
                    self.views.remove(&pane.instance);
                }
                Some(_) => continue,
                None => {}
            }
            let own = self
                .pane_keys
                .entry(pane.instance)
                .or_insert_with(|| (cx.focus_handle(), None))
                .0
                .clone();
            let (app, key, kind) = (self.app.clone(), self.key, self.kind);
            let (help, dark) = (self.help.clone(), self.dark.clone());
            let desk_window = self.window.clone();
            let menus = (self.overlays.clone(), self.menu.clone());
            let rows = self.rows.clone();
            let (content, instance) = (pane.content, pane.instance);
            let slices = self.panes.update(cx, |panes, cx| panes.of(instance, cx));
            let view = cx.new(|cx| {
                let strip = cx.new(|cx| {
                    let root = desk_window.clone();
                    let drawn = (&slices.strip, rows);
                    Strip::new((key, kind), &app, drawn, menus, root, window, cx)
                });
                let body = match (seat, content) {
                    (Some(seat), _) => Body::Seat(Observed::new(&seat, cx)),
                    (None, Content::View(_)) => Body::Missing,
                    (None, Content::Help) => Body::Help(cx.new(|cx| HelpPane::new(&help, key, cx))),
                    (None, Content::Memory) => {
                        Body::Memory(cx.new(|cx| MemoryPane::new(&app, &dark, key, cx)))
                    }
                    (None, Content::Settings) => {
                        let own = (app.windows)
                            .update(cx, |windows, cx| windows.settings_entities(key, cx));
                        match own {
                            Some(own) => Body::Settings(cx.new(|cx| {
                                let menu = cx.focus_handle();
                                OverlayLayer::new(app.clone(), key, &own, menu, window, cx).alone()
                            })),
                            None => Body::Missing,
                        }
                    }
                    (None, Content::HaloLog) => {
                        Body::HaloLog(cx.new(|cx| HaloLogPane::new(&app, &dark, window, cx)))
                    }
                    (None, Content::Empty) => Body::Empty(cx.new(|cx| {
                        EmptyPane::window(
                            &app,
                            key,
                            instance,
                            desk_window.clone(),
                            &own,
                            &slices.strip,
                            window,
                            cx,
                        )
                    })),
                };
                PaneView {
                    drawn: Observed::new(&slices.pane, cx),
                    drawn_as_it_stood: PaneDrawn::default(),
                    strip_that_stood: None,
                    strip,
                    key,
                    kind,
                    own,
                    body,
                }
            });
            self.views.insert(pane.instance, view);
            views_moved = true;
        }
        if views_moved {
            cx.notify();
        }
    }

    fn drawn(&mut self, drawn: &Drawn, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.layout(cx);
        if drawn.layout != layout {
            return;
        }
        self.close_a_menu_gone(&layout, cx);
        let front = layout.front_pane().map(|pane| pane.instance);
        let is_in_the_front_row = |instance: u64| {
            let mut row = layout.front_tabs().into_iter();
            row.any(|index| layout.panes[index].instance == instance)
        };
        let turned_by_its_tab = self.front != front
            && drawn
                .had_the_keys_on_its_tabs
                .is_some_and(is_in_the_front_row);
        let moved = self.front_pane_or_layout_changed(&layout, cx);
        for index in layout.shown() {
            let pane = &layout.panes[index];
            let restore = moved & (layout.front() == Some(index));
            let tabs = self.tabs(pane.instance, cx);
            match tabs.filter(|_| restore & turned_by_its_tab) {
                Some(tabs) => tabs.focus(window, cx),
                None => self.pane_focus(pane.instance, restore, window, cx),
            }
        }
    }

    /// Where the keys stand on the tabs of the pane `instance`, while it has any.
    pub(in crate::shell) fn tabs(&self, instance: u64, cx: &App) -> Option<FocusHandle> {
        let strip = self.views.get(&instance)?.read(cx).strip.read(cx);
        let has_tabs = !strip.drawn.read(cx).get().tabs.is_empty();
        has_tabs.then(|| strip.stop.clone())
    }

    /// An open menu holds the desk's keys and presses: one whose button is gone would hold them with nothing
    /// drawn to close.
    fn close_a_menu_gone(&self, layout: &layout::Layout, cx: &mut App) {
        let Some(Overlay::Menu(menu)) = *self.overlays.read(cx).get() else {
            return;
        };
        let Some(pane) = menu.pane() else {
            return;
        };
        let mut shown = layout.shown().into_iter();
        let is_shown = shown.any(|index| layout.panes[index].instance == pane);
        let view = self.views.get(&pane).filter(|_| is_shown);
        let has_its_button = view.is_some_and(|view| {
            let strip = view.read(cx).strip.read(cx);
            strip.drawn.read(cx).get().opens(menu)
        });
        if !has_its_button {
            self.overlays
                .update(cx, |overlays, cx| overlays.close(Overlay::Menu(menu), cx));
        }
    }

    fn front_pane_or_layout_changed(&mut self, layout: &layout::Layout, cx: &mut App) -> bool {
        let covered = self.overlays.read(cx).get().is_some();
        if covered {
            return false;
        }
        let front = layout.front_pane().map(|pane| pane.instance);
        let turned = std::mem::replace(&mut self.front, front) != front;
        std::mem::take(&mut self.panes_moved) || turned
    }

    fn pane_focus(
        &mut self,
        instance: u64,
        restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((own, last)) = self.pane_keys.get_mut(&instance) else {
            return;
        };
        if own.contains_focused(window, cx) {
            *last = window.focused(cx);
        }
        if !restore {
            return;
        }
        let (own, last) = (own.clone(), last.clone());
        match last {
            Some(last) if own.contains(&last, window) => last.focus(window, cx),
            _ => {
                own.focus(window, cx);
                window.focus_next(cx);
                if !own.contains_focused(window, cx) {
                    own.focus(window, cx);
                }
            }
        }
    }

    fn stands_over(&self, cx: &App) -> Option<f32> {
        let over = self.stands.tall();
        let layout = self.desk.read(cx).get();
        let unseeded = self.kind == WindowKind::Console && !layout.initialized;
        (layout.over != over || unseeded).then_some(over)
    }

    fn shown(
        desk: &Entity<Desk>,
        windows: &Entity<Windows>,
        console: Option<WindowKey>,
        over: f32,
        cx: &mut App,
    ) {
        desk.update(cx, |desk, cx| desk.stand_over(over, cx));
        let Some(console) = console.filter(|_| !desk.read(cx).get().initialized) else {
            return;
        };
        if let Some(program) = windows.read(cx).last_shown_in(console) {
            desk.update(cx, |desk, cx| desk.seed(program, cx));
        }
    }
}

impl Render for PaneLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.panes", 1);
        let layout = self.layout(cx);
        if layout
            .panes
            .iter()
            .all(|pane| self.views.contains_key(&pane.instance))
        {
            let has_the_keys_on_its_tabs = |pane: &u64| {
                let tabs = self.tabs(*pane, cx);
                tabs.is_some_and(|tabs| tabs.is_focused(window))
            };
            let had_the_keys_on_its_tabs =
                (self.views.keys().copied()).find(has_the_keys_on_its_tabs);
            cx.emit(Drawn {
                layout: layout.clone(),
                had_the_keys_on_its_tabs,
            });
        }
        let this = cx.entity();
        let (layer, desk, windows) = (this.clone(), self.desk.clone(), self.app.windows.clone());
        let console = self.kind == WindowKind::Console;
        let seeded = console.then_some(self.key);
        let (tall, page) = (px(self.stands.tall()), self.page.clone());
        let canvas = canvas(
            move |bounds, window, cx| {
                if let Some(over) = layer.read(cx).stands_over(cx) {
                    window
                        .on_next_frame(move |_, cx| Self::shown(&desk, &windows, seeded, over, cx));
                }
                window.insert_hitbox(bounds, HitboxBehavior::Normal).id
            },
            move |bounds, hitbox, window, _| {
                let begins = bounds.origin + point(px(0.), tall);
                page.set(begins);
                pane_drag::raise(this.clone(), begins, hitbox, window);
            },
        )
        .absolute()
        .size_full();
        let line_grip = self.line_grip(cx);
        let page = || div().absolute().left_0().right_0().bottom_0().top(tall);
        let on_the_desk = match layout.desk {
            Some(_) => layout.shown(),
            None => layout.front().into_iter().collect(),
        };
        let bare =
            AnyView::from(self.empty_desk.clone()).cached(StyleRefinement::default().size_full());
        if on_the_desk.is_empty() {
            self.kept.draws_the_bare_desk();
            return div()
                .relative()
                .size_full()
                .child(canvas)
                .child(page().child(kept::bare_desk(bare)))
                .into_any_element();
        }
        let some_left_out = on_the_desk.len() < layout.panes.len();
        let says_why = layout.unread() && (console || some_left_out);
        let why = says_why.then(|| {
            AnyView::from(self.empty_desk.clone())
                .cached(StyleRefinement::default().absolute().size_full())
        });
        let places = on_the_desk.into_iter().filter_map(|index| {
            let instance = layout.panes[index].instance;
            Some(kept::Place {
                instance,
                frame: layout.frame(index),
                view: self.views.get(&instance)?.clone(),
            })
        });
        let places: Vec<_> = places.collect();
        let desk_stood_bare = self.empty_desk.read(cx).stood_bare();
        self.kept.draws(&places, desk_stood_bare, window, cx);
        for (instance, view) in &self.views {
            let stood = self.kept.strip_that_stood(*instance, cx);
            view.update(cx, |view, _| view.strip_that_stood = stood);
        }
        let views = places.iter().enumerate().flat_map(|(rank, place)| {
            let what_stood = self.kept.pane_that_stood(place.instance);
            let drawn = std::iter::once(place.element()).chain(what_stood);
            drawn.map(move |drawn| crate::render::deferred::clipped(drawn, rank))
        });
        let ink =
            super::super::ink::Ink::of(ducktape_host::theme::chosen(cx), *self.dark.read(cx).get());
        let strip = strip_height(console);
        let desk_that_stood = self.kept.desk_that_stood(bare, strip, ink.bg);
        let desk_that_stood = desk_that_stood.map(|desk| crate::render::deferred::clipped(desk, 0));
        let over_the_panes = layout.panes.len();
        let lines = layout.lines().into_iter().enumerate();
        let lines = lines.map(|(nth, line)| {
            let over_the_frame = usize::from(self.holds(nth)) * 2;
            let line = self.line(nth, line, &ink, cx);
            crate::render::deferred::clipped(line, over_the_panes + over_the_frame)
        });
        let lines: Vec<_> = lines.collect();
        let round_the_keys = layout.round_the_keys().map(|at| {
            let frame = (div().absolute().left(px(at.x)).top(px(at.y)))
                .w(px(at.w))
                .h(px(at.h))
                .border_1()
                .border_color(ink.accent);
            crate::render::deferred::clipped(frame.into_any_element(), over_the_panes + 1)
        });
        div()
            .relative()
            .size_full()
            .child(crate::render::deferred::clipped(
                canvas.into_any_element(),
                over_the_panes,
            ))
            .child(line_grip)
            .child(
                page()
                    .id("panes")
                    .overflow_hidden()
                    .children(why)
                    .children(views)
                    .children(lines)
                    .children(round_the_keys),
            )
            .child(page().children(desk_that_stood))
            .into_any_element()
    }
}

fn counts_a_draw(seat: &Seat) {
    let (program, instance) = (seat.program(), seat.instance());
    let view = crate::perf::Key::View { program, instance };
    crate::perf::count(view, "draws", 1);
}

pub(in crate::shell) fn fitted_seat_element(entity: &Entity<Seat>, cx: &App) -> AnyElement {
    counts_a_draw(entity.read(cx));
    Seat::fitted(entity, cx)
}

/// As [`seat_element`], for the view that stays over every screen: nothing stands in for one on its
/// way or one that stopped, and a press beside what it draws goes to what lies beneath.
pub(in crate::shell) fn seat_over_all(entity: &Entity<Seat>, cx: &App) -> Option<AnyElement> {
    let seat = entity.read(cx);
    counts_a_draw(seat);
    let tree = seat.tree().filter(|_| seat.standin().is_none())?;
    let program = seat.program();
    let view = seat
        .viewed()
        .debug_selector(move || format!("seat/{program}"))
        .size_full()
        .child(AnyView::from(tree).cached(StyleRefinement::default().size_full()));
    Some(view.into_any_element())
}

pub(in crate::shell) fn seat_element(entity: &Entity<Seat>, cx: &App) -> AnyElement {
    let seat = entity.read(cx);
    counts_a_draw(seat);
    match (seat.standin(), seat.tree()) {
        (Some(standin), _) => standin.element(entity.clone(), cx),
        (None, Some(tree)) => {
            let program = seat.program();
            let drawn = seat
                .viewed()
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .occlude()
                .child(
                    div()
                        .debug_selector(move || format!("seat/{program}"))
                        .size_full()
                        .min_w(px(seat.min_width(cx)))
                        .child(AnyView::from(tree).cached(StyleRefinement::default().size_full())),
                );
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(seat.notice().element(entity.clone(), cx))
                .child(drawn)
                .into_any_element()
        }
        (None, None) => Standin::before_it_draws(seat, cx),
    }
}

/// What a pane shows: its seat's tree or standin, the app's own Help, Settings,
/// or an empty window's finder where no view has a page for it, each a cached view of its own; or debug mode's
/// Memory window, uncached, so it reads on every frame the window draws.
enum Body {
    Seat(Observed<Seat>),
    Empty(Entity<EmptyPane>),
    Help(Entity<HelpPane>),
    Memory(Entity<MemoryPane>),
    Settings(Entity<OverlayLayer>),
    HaloLog(Entity<HaloLogPane>),
    /// A view pane whose seat is not there yet: nothing, until `Seats` says.
    Missing,
}

impl Body {
    /// A seat came where none was, or an empty tab lost the one whose page it showed.
    fn gives_way_to(&self, seat: Option<&Entity<Seat>>, pane: &layout::Pane) -> bool {
        match self {
            Body::Missing | Body::Empty(_) => seat.is_some(),
            Body::Seat(_) => seat.is_none() && pane.is_empty(),
            _ => false,
        }
    }
}

pub(in crate::shell) struct PaneView {
    key: WindowKey,
    kind: WindowKind,
    drawn: Observed<Derived<PaneDrawn>>,
    drawn_as_it_stood: PaneDrawn,
    strip_that_stood: Option<Entity<Strip>>,
    strip: Entity<Strip>,
    own: FocusHandle,
    body: Body,
}

impl PaneView {
    fn has_come(&self, cx: &App) -> bool {
        match &self.body {
            Body::Seat(seat) => seat.entity().read(cx).has_come(),
            Body::Missing => false,
            _ => true,
        }
    }

    fn goes_on_with(&self, wait: Wait, cx: &mut App) {
        let Body::Seat(seat) = &self.body else {
            return;
        };
        let instance = seat.entity().read(cx).instance();
        let rows = self.strip.read(cx).rows.clone();
        rows.goes_on_with(instance, wait.clone());
        let seat = seat.entity().clone();
        seat.update(cx, |seat, cx| seat.goes_on_with(wait, cx));
    }

    fn went_to_another_window(&self, cx: &App) -> bool {
        let is_open = match &self.body {
            Body::Seat(seat) => seat.entity().read(cx).is_open(),
            _ => false,
        };
        is_open && !self.drawn.read(cx).get().here
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.body {
            Body::Seat(seat) => seat_element(seat.entity(), cx),
            Body::Help(help) => AnyView::from(help.clone())
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            Body::Empty(empty) => AnyView::from(empty.clone())
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            Body::Memory(memory) => AnyView::from(memory.clone()).into_any_element(),
            Body::HaloLog(log) => AnyView::from(log.clone())
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            Body::Settings(settings) => div()
                .relative()
                .size_full()
                .child(
                    AnyView::from(settings.clone()).cached(StyleRefinement::default().size_full()),
                )
                .into_any_element(),
            Body::Missing => div().size_full().into_any_element(),
        }
    }

    fn place(
        &self,
        drawn: &PaneDrawn,
        contents: Vec<AnyElement>,
        ink: &super::super::ink::Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let PaneDrawn { index, on_desk, .. } = *drawn;
        let window = window_name(&drawn.label, drawn.content, Tongue::of(cx));
        let body = div()
            .id("pane")
            .debug_selector(move || format!("pane/{index}"))
            .flex()
            .flex_col()
            .bg(ink.bg)
            .overflow_hidden()
            .control_known_as(format!("pane/{index}").into(), Role::Group, window)
            .children(contents);
        Self::at_its_frame(body.when(on_desk, |body| body.occlude()), drawn).into_any_element()
    }

    fn at_its_frame(pane: Stateful<Div>, drawn: &PaneDrawn) -> Stateful<Div> {
        match (drawn.on_desk, drawn.frame) {
            (false, _) => pane.size_full(),
            (true, None) => pane.absolute().top_0().left_0().size_full(),
            (true, Some(at)) => (pane.absolute().left(px(at.x)).top(px(at.y)))
                .w(px(at.w))
                .h(px(at.h)),
        }
    }

    fn body_as_it_stood(&self, cx: &mut Context<Self>) -> AnyElement {
        let stood = &self.drawn_as_it_stood;
        if !stood.here {
            return div().into_any_element();
        }
        let ink = super::super::ink::Ink::of(ducktape_host::theme::chosen(cx), stood.dark);
        let strip = div().h(px(strip_height(stood.on_desk))).flex_shrink_0();
        let view = (div().id("view").relative().flex_1().min_h_0().w_full())
            .bg(ink.bg)
            .child(self.body(cx))
            .child(kept::meets_the_press());
        let pane = crate::a11y::leaving(div().id("pane"))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(strip)
            .child(view);
        Self::at_its_frame(pane, stood).into_any_element()
    }
}

impl Render for PaneView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.drawn.read(cx).get().clone();
        let has_its_place = drawn.here && !drawn.covered;
        if !has_its_place {
            return self.body_as_it_stood(cx);
        }
        self.drawn_as_it_stood = drawn.clone();
        let index = drawn.index;
        if crate::perf::on() {
            crate::perf::count(
                crate::perf::Key::Window(self.key),
                crate::runtime::intern(&format!("renders.pane.{index}")),
                1,
            );
        }
        let ink = super::super::ink::Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        let view = self.body(cx);
        let view = crate::a11y::Patch::default()
            .keys_fallback()
            .on(div()
                .id("view")
                .control_known_as(
                    format!("pane/{index}/view").into(),
                    Role::Group,
                    match &drawn.title {
                        Some(title) => Words::as_is(format!("{}, {title}", drawn.label)),
                        None => drawn.label.clone(),
                    },
                )
                .when(self.kind == WindowKind::Console, |view| {
                    let chord = match drawn.nth.filter(|nth| *nth < 9) {
                        Some(nth) => shortcuts::nth(Does::TabByNumber, nth, cx),
                        None => shortcuts::label(Does::NextWindow, cx),
                    };
                    view.when_some(chord, |view, chord| view.aria_keyshortcuts(chord))
                })
                .track_focus(&self.own))
            .flex_1()
            .min_h_0()
            .w_full()
            .child(view);
        let strip = match drawn.strip_grows {
            true => self.strip.clone().into_any_element(),
            false => AnyView::from(self.strip.clone())
                .cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(strip_height(drawn.on_desk)))
                        .flex_shrink_0(),
                )
                .into_any_element(),
        };
        let strip = match self.strip_that_stood.clone() {
            Some(stood) => kept::unseen_over_what_stood(strip, stood),
            None => strip,
        };
        self.place(&drawn, vec![strip, view.into_any_element()], &ink, cx)
    }
}

pub(in crate::shell) struct Strip {
    key: WindowKey,
    kind: WindowKind,
    window: WeakEntity<WindowRoot>,
    drawn: Observed<Derived<StripDrawn>>,
    drawn_as_it_stood: StripDrawn,
    tabs_that_stand: Range<usize>,
    rows: Rows,
    stop: FocusHandle,
    overlays: Entity<Overlays>,
    menu: Option<FocusHandle>,
    notifications: Entity<Notifications>,
    prefs: Entity<Slice<Prefs>>,
    _names_its_window: Option<Subscription>,
}

#[derive(Clone, Copy)]
enum PaneAction {
    Another,
    Alone,
    Split,
    PopOut,
    PopIn,
    Close,
    CloseTabs,
    CopyLink,
    TextLarger,
    TextSmaller,
    TextAsTheOthers,
    Back,
    More,
}

impl PaneAction {
    fn of(shown: &StripDrawn) -> Vec<Self> {
        match shown.on_desk {
            true => Self::those([
                (Self::Split, shown.alone == Some(true)),
                (Self::More, true),
                (Self::Close, shown.tabs.is_empty()),
            ]),
            false => Self::those([
                (Self::CopyLink, shown.is_view),
                (Self::PopIn, shown.pops_in),
                (Self::More, shown.is_view),
                (Self::Close, true),
            ]),
        }
    }

    /// The rows of `More`.
    fn listed(shown: &StripDrawn) -> Vec<Self> {
        Self::those([
            (Self::CopyLink, shown.on_desk & shown.is_view),
            (Self::Another, shown.on_desk),
            (Self::Alone, shown.alone == Some(false)),
            (Self::PopOut, shown.on_desk & shown.is_view),
            (Self::TextLarger, shown.is_view),
            (Self::TextSmaller, shown.is_view),
            (Self::TextAsTheOthers, shown.is_view),
            (Self::CloseTabs, !shown.tabs.is_empty()),
        ])
    }

    fn is_off(self, shown: &StripDrawn) -> bool {
        let size = shown.text_size;
        match self {
            Self::TextLarger => size.larger() == size,
            Self::TextSmaller => size.smaller() == size,
            Self::TextAsTheOthers => !shown.has_a_text_size_of_its_own,
            _ => false,
        }
    }

    fn is_a_step(self) -> bool {
        matches!(self, Self::TextLarger | Self::TextSmaller)
    }

    fn those<const N: usize>(actions: [(Self, bool); N]) -> Vec<Self> {
        let there = actions.into_iter().filter(|(_, there)| *there);
        there.map(|(action, _)| action).collect()
    }

    fn is_of_one_window(self) -> bool {
        !matches!(
            self,
            Self::Another | Self::Split | Self::Back | Self::CloseTabs
        )
    }

    fn chord(self, cx: &App) -> Option<String> {
        match self {
            Self::Alone | Self::Split => shortcuts::label(Does::Alone, cx),
            Self::Back => shortcuts::label(Does::Back, cx),
            Self::TextLarger => shortcuts::label(Does::WindowTextLarger, cx),
            Self::TextSmaller => shortcuts::label(Does::WindowTextSmaller, cx),
            Self::TextAsTheOthers => shortcuts::label(Does::WindowTextReset, cx),
            _ => None,
        }
    }

    fn parts(
        self,
        label: &Words,
        content: Content,
        t: Tongue,
    ) -> (&'static str, Words, gpui_kit::assets::IconName) {
        use gpui_kit::assets::IconName;
        let window = window_name(label, content, t);
        match self {
            Self::Another => (
                "another",
                match content {
                    Content::Empty => say!(t, open_another_new_tab),
                    _ => say!(t, open_another_in_a_new_tab, label),
                },
                IconName::Plus,
            ),
            Self::Alone => ("alone", say!(t, show_only_this_window), IconName::Maximize),
            Self::Split => ("split", say!(t, show_split_again), IconName::Minimize),
            Self::PopOut => (
                "popout",
                say!(t, move_to_new_window),
                IconName::SquareArrowOutUpRight,
            ),
            Self::PopIn => (
                "popin",
                say!(t, move_label_to_main_window, label),
                IconName::ArrowDownLeft,
            ),
            Self::Close => ("close", say!(t, close_window, window), IconName::X),
            Self::CloseTabs => ("close-tabs", say!(t, close_all_tabs), IconName::X),
            Self::CopyLink => ("copy-link", say!(t, copy_link), IconName::Link),
            Self::TextLarger => (
                "text-larger",
                say!(t, larger_text_in_this_window),
                IconName::AArrowUp,
            ),
            Self::TextSmaller => (
                "text-smaller",
                say!(t, smaller_text_in_this_window),
                IconName::AArrowDown,
            ),
            Self::TextAsTheOthers => (
                "text-reset",
                say!(t, same_text_size_as_other_windows),
                IconName::ALargeSmall,
            ),
            Self::Back => ("back", say!(t, back), IconName::ArrowLeft),
            Self::More => ("more", say!(t, menu_of_window, window), IconName::Ellipsis),
        }
    }
}

impl Strip {
    fn new(
        (key, kind): (WindowKey, WindowKind),
        app: &Entities,
        (drawn, rows): (&Entity<Derived<StripDrawn>>, Rows),
        (overlays, menu): (Entity<Overlays>, Option<FocusHandle>),
        root: WeakEntity<WindowRoot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let has_a_window_of_its_own = kind != WindowKind::Console;
        let names_its_window = has_a_window_of_its_own.then(|| {
            name_the_window(drawn.read(cx).get(), window);
            cx.observe_in(drawn, window, |_, drawn, window, cx| {
                name_the_window(drawn.read(cx).get(), window)
            })
        });
        Self {
            key,
            kind,
            window: root,
            drawn: Observed::new(drawn, cx),
            drawn_as_it_stood: StripDrawn::default(),
            tabs_that_stand: 0..0,
            rows,
            stop: cx.focus_handle().tab_stop(true),
            overlays,
            menu,
            notifications: app.notifications.clone(),
            prefs: app.prefs.clone(),
            _names_its_window: names_its_window,
        }
    }

    fn pane_message(&self, message: PaneMessage, window: &mut Window, cx: &mut App) {
        let _ = self
            .window
            .update(cx, |desk, cx| desk.pane_message(message, window, cx));
    }

    fn size_text(&self, instance: u64, step: Step, cx: &mut App) {
        let _ = self
            .window
            .update(cx, |root, cx| root.size_window(instance, step, cx));
    }

    fn link_of(&self, index: usize, cx: &App) -> Option<String> {
        let root = self.window.upgrade()?;
        let root = root.read(cx);
        let chain = &root.app.session.read(cx).get().chain;
        let panes = &root.desk.read(cx).get().panes;
        panes.get(index).and_then(|pane| pane.link(chain))
    }

    fn act(
        &self,
        action: PaneAction,
        copies: Option<&Copies>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.drawn.read(cx).get();
        let (index, instance, content) = (shown.index, shown.instance, shown.content);
        let message = match action {
            PaneAction::Another => PaneMessage::Another(content),
            PaneAction::Alone | PaneAction::Split => PaneMessage::Alone(index),
            PaneAction::Close => PaneMessage::Close(index),
            PaneAction::CloseTabs => PaneMessage::CloseTabs(index),
            PaneAction::PopOut => PaneMessage::PopOut { index, at: None },
            PaneAction::PopIn => PaneMessage::PopIn,
            PaneAction::Back => PaneMessage::Back,
            PaneAction::TextLarger => {
                self.size_text(instance, Some(TextSize::larger), cx);
                return;
            }
            PaneAction::TextSmaller => {
                self.size_text(instance, Some(TextSize::smaller), cx);
                return;
            }
            PaneAction::TextAsTheOthers => {
                self.size_text(instance, None, cx);
                return;
            }
            PaneAction::More => {
                self.toggle(Popover::Window(instance), cx);
                return;
            }
            PaneAction::CopyLink => {
                if let Some((copies, link)) = copies.zip(self.link_of(index, cx)) {
                    super::super::spoken::copy(copies, link, cx)
                }
                return;
            }
        };
        self.pane_message(message, window, cx);
    }

    /// `copies` is what the strip was asked to copy so far, which the button that copies says, or the one
    /// whose menu does.
    fn pane_button(
        &self,
        action: PaneAction,
        copies: Option<&Copies>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover = ink.surface;
        let shown = &self.drawn_as_it_stood;
        let (id, name, glyph) = action.parts(&shown.label, shown.content, Tongue::of(cx));
        let known_as = format!("pane/{}/{id}", shown.index);
        let tip = ink::tip(name.clone());
        let name = match action.is_of_one_window() {
            true => titled(name, shown.title.as_deref()),
            false => name,
        };
        let copies = copies.filter(|_| matches!(action, PaneAction::CopyLink | PaneAction::More));
        let glyph = div().child(gpui_kit::component::Icon::new(glyph).size(px(18.)));
        let glyph = match copies {
            Some(copies) => {
                let mark = |path, lit| div().child(ink::icon(path, lit).size(px(18.)));
                let failed = mark("icons/circle-x.svg", ink.danger);
                copies.mark(mark("icons/check.svg", ink.ok), failed, glyph, cx)
            }
            None => glyph,
        };
        let copies = copies.cloned();
        crate::a11y::keyboard(
            div()
                .id(id)
                .tooltip(tip)
                .control_known_as(known_as.into(), Role::Button, name)
                .when_some(action.chord(cx), |button, chord| {
                    button.aria_keyshortcuts(chord)
                })
                .size(px(BUTTON))
                .text_color(ink.muted)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.act(action, copies.as_ref(), window, cx);
                }))
                .child(glyph),
            ink.ink,
        )
    }

    fn title_bar(&self, ink: &Ink, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.drawn_as_it_stood.clone();
        let StripDrawn {
            index,
            focused,
            on_desk,
            ..
        } = shown;
        let copies = (shown.is_view).then(|| Copies::of(&"copy-link".into(), window, cx));
        let buttons = PaneAction::of(&shown).into_iter();
        let buttons: Vec<_> = buttons
            .map(|action| match action {
                PaneAction::More => self.more(&shown, copies.as_ref(), ink, window, cx),
                action => self
                    .pane_button(action, copies.as_ref(), ink, cx)
                    .into_any_element(),
            })
            .collect();
        let controls = div()
            .flex()
            .items_center()
            .gap(px(if on_desk { GAP } else { 2. }))
            .children(buttons);
        let lights = theme::traffic_lights(window).filter(|_| !on_desk);
        let console = self.kind == WindowKind::Console;
        let tools = (!console && shown.headless && index == 0)
            .then(|| self.window.upgrade())
            .flatten()
            .and_then(|root| root.read(cx).chrome.clone())
            .map(gpui_kit::AnyView::from);
        let moves_the_window = shown.tops_the_window && theme::traffic_lights(window).is_some();
        let has_a_place_beside = shown.alone.is_some();
        let back = (shown.leads_back).then(|| self.pane_button(PaneAction::Back, None, ink, cx));
        let (left, right) = match on_desk {
            true => sides(&shown),
            false => (lights.unwrap_or(12.), 2.),
        };
        let named = match shown.tabs.is_empty() {
            true => self.named(&shown, on_desk || lights.is_some(), moves_the_window, ink),
            false => self.tabs(&shown, ink, window, cx),
        };
        div()
            .id("strip")
            .relative()
            .h(px(strip_height(on_desk)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(GAP))
            .pl(px(left))
            .pr(px(right))
            .border_b_1()
            .border_color(ink.line)
            .bg(match focused && !on_desk {
                true => ink.surface,
                false => ink.bg,
            })
            .when(has_a_place_beside, |strip| {
                strip.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if event.click_count == 2 {
                            window.prevent_default();
                            this.pane_message(PaneMessage::Alone(index), window, cx);
                        }
                    }),
                )
            })
            .children(back)
            .child(named)
            .children(tools)
            .child(controls)
            .into_any_element()
    }

    /// The name of the window a strip shows, which carries it; in an OS window whose own title bar says it,
    /// room alone. Where the strip moves the window its words alone carry it, and the room beside them does not.
    fn named(
        &self,
        shown: &StripDrawn,
        says_it: bool,
        moves_the_window: bool,
        ink: &Ink,
    ) -> AnyElement {
        let carries = |what: AnyElement| {
            let words = shown.title.clone();
            let words = words.unwrap_or_else(|| shown.label.to_string());
            let (id, load) = (("strip", shown.instance), Load::Own(shown.instance));
            lifts(id, load, words, what)
        };
        let title = div().flex().items_center().flex_1().min_w_0().h_full();
        let title = title.when(says_it, |title| {
            let said = std::iter::once(&*shown.label)
                .chain(shown.title.as_deref())
                .chain(shown.within.iter().map(String::as_str));
            let said = Words::as_is(said.collect::<Vec<_>>().join(", "));
            let known_as = format!("pane/{}/title", shown.index);
            let named = div().id("title").flex().items_center().gap(px(8.));
            let named = named.flex_1().min_w_0().h_full();
            let named = crate::a11y::read_as_known(named, known_as.into(), said);
            let name = self.name(shown, ink).into_any_element();
            let name = match moves_the_window {
                true => carries(name),
                false => name,
            };
            title.child(named.child(name).children(Self::folders(shown, ink)))
        });
        match moves_the_window {
            true => title.into_any_element(),
            false => carries(title.into_any_element()),
        }
    }

    fn name(&self, shown: &StripDrawn, ink: &Ink) -> Div {
        let name = || ink::sans(500, ink::BODY).text_color(ink.ink);
        let label = match shown.title {
            Some(_) => ink::sans(400, ink::BODY).text_color(ink.muted),
            None => name(),
        };
        let label = label.flex_shrink_0().child(shown.label.clone());
        let label = (self.rows).until_it_is_named(shown.instance, label, shown.name_is_out);
        let title = (shown.title.clone()).map(|title| name().min_w_0().truncate().child(title));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .h_full()
            .child(label)
            .children(title)
    }

    /// The folders the window's thing is in, in the room its name leaves.
    fn folders(shown: &StripDrawn, ink: &Ink) -> Option<impl IntoElement + use<>> {
        (!shown.within.is_empty()).then(|| {
            crate::a11y::said_otherwise(ink::sans(400, ink::SECONDARY))
                .text_color(ink.muted)
                .flex_1()
                .min_w_0()
                .truncate()
                .child(shown.within.join(" / "))
        })
    }

    fn permission_bar(
        &self,
        program: &'static str,
        ink: &super::super::ink::Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        use super::super::ink::*;
        use crate::runtime::notify::Permission;
        let name = self.drawn_as_it_stood.label.clone();
        let at = crate::runtime::slug(program);
        let (notifications, prefs) = (self.notifications.clone(), self.prefs.clone());
        let button = |id: &str, text: Words, filled: bool, answer: Box<dyn Fn(&mut App)>| {
            bar_button(format!("notify-ask/{at}/{id}"), text, filled, ink, answer)
        };
        bar(
            format!("notify-ask/{at}"),
            say!(Tongue::of(cx), name_wants_to_show_desktop, name),
            ink,
        )
        .child(
            gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Bell)
                .size(px(14.))
                .text_color(ink.ink),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(sans(500, BODY).text_color(ink.ink).child(say!(
                    Tongue::of(cx),
                    name_wants_to_show_desktop,
                    name
                ))),
        )
        .child(button("allow", say!(t, allow), true, {
            let notifications = notifications.clone();
            Box::new(move |cx| {
                super::super::entities::permission(
                    &notifications,
                    &prefs,
                    program,
                    Permission::Allow,
                    cx,
                )
            })
        }))
        .child(button(
            "not-now",
            say!(t, not_now),
            false,
            Box::new(move |cx| {
                notifications.update(cx, |notifications, cx| notifications.not_now(program, cx))
            }),
        ))
        .into_any_element()
    }
}

/// The system calls a view's own window by the pane in front in it.
fn name_the_window(front: &StripDrawn, window: &mut Window) {
    if !(front.here & front.focused) {
        return;
    }
    let name = match &front.title {
        Some(title) => format!("{} — {title}", front.label),
        None => front.label.to_string(),
    };
    window.set_window_title(&name);
}

fn window_name(label: &Words, content: Content, t: Tongue) -> Words {
    match content {
        Content::Empty => say!(t, empty_window),
        _ => say!(t, label_window, label),
    }
}

/// `name`, and which of the program's windows it is of.
fn titled(name: Words, title: Option<&str>) -> Words {
    match title {
        Some(title) => Words::joined([name, Words::as_is(title.to_owned())], ", "),
        None => name,
    }
}

fn bar(id: String, announced: Words, ink: &super::super::ink::Ink) -> Stateful<Div> {
    crate::a11y::live(
        div().id(SharedString::from(id)),
        Role::Group,
        accesskit::Live::Polite,
        announced,
    )
    .flex_shrink_0()
    .flex()
    .items_center()
    .gap(px(12.))
    .px(px(14.))
    .py(px(10.))
    .bg(ink.surface)
    .border_b_1()
    .border_color(ink.line)
}

fn bar_button(
    id: String,
    text: Words,
    filled: bool,
    ink: &super::super::ink::Ink,
    answer: Box<dyn Fn(&mut App)>,
) -> AnyElement {
    use super::super::ink::{BODY, sans, tall};
    crate::a11y::keyboard(
        sans(500, BODY)
            .id(SharedString::from(id))
            .control(Role::Button, text.clone())
            .h(px(tall(30.)))
            .px(px(12.))
            .flex()
            .flex_shrink_0()
            .items_center()
            .cursor_pointer()
            .border(px(1.5))
            .border_color(ink.ink)
            .when(filled, |button| button.bg(ink.ink).text_color(ink.bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                answer(cx);
            })
            .child(text),
        ink.ink,
    )
    .into_any_element()
}

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.drawn.read(cx).get();
        let has_its_place = drawn.here & !drawn.covered;
        match has_its_place {
            true => {
                self.drawn_as_it_stood = drawn.clone();
                self.tabs_that_stand = self.rows.stand(&self.drawn_as_it_stood);
            }
            false => self.drawn_as_it_stood.open = None,
        }
        let StripDrawn {
            here,
            index,
            content,
            asking,
            dark,
            ..
        } = self.drawn_as_it_stood;
        if !here {
            return div().into_any_element();
        }
        if crate::perf::on() {
            crate::perf::count(
                crate::perf::Key::Window(self.key),
                crate::runtime::intern(&format!("renders.strip.{index}")),
                1,
            );
        }
        let ink = super::super::ink::Ink::of(ducktape_host::theme::chosen(cx), dark);
        let title = self.title_bar(&ink, window, cx);
        let asking = (content.program().filter(|_| asking))
            .map(|program| self.permission_bar(program, &ink, cx));
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(title)
            .children(asking)
            .into_any_element()
    }
}
