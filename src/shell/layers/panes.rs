//! One window's panes, drawn. `PaneLayer` keeps a `PaneView` per pane its
//! `Desk` holds, hands the keys to the one in front, holds one for the
//! pointer (`pane_drag.rs`) or the keyboard (`pane_hold.rs`), and reports
//! the desk's size. A `PaneView` draws a pane's strip (`Strip`: its title
//! bar and, while its view asks to notify, the permission bar), its body (a
//! seat's tree, an empty window's finder or Help) and its grips; the strip
//! and each body are cached views of their own. Neither layer nor pane view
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
//! Where panes sit, stack and which has the keys is the window's `Desk`
//! (`ui::layout`); this file draws it and sends `PaneMessage`s through
//! the window (`WindowRoot::pane_message`).

use super::super::entities::{
    Derived, Desk, Entities, HelpDrawn, Notifications, Observed, Overlays, PaneDrawn, Panes, Prefs,
    Seats, Slice, Stands, StripDrawn, WindowEntities, Windows,
};
use super::super::{
    PaneMessage, WindowKey, WindowKind, WindowRoot, chord_label, layout, pane_drag, pane_hold,
    theme,
};
use super::{ArtifactPane, EmptyPane, HaloLogPane, HelpPane, MemoryPane, OverlayLayer};
use crate::a11y::Control as _;
use crate::runtime::Seat;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;

pub(in crate::shell) use layout::{BORDER, TITLE};
pub(in crate::shell) const FILL_STRIP: f32 = 36.;

pub(in crate::shell) fn view_body(
    on_desk: bool,
    layout: &layout::Layout,
    index: usize,
) -> Option<(f32, f32)> {
    let desk = (layout.desk).map(|(width, height)| (width, height - layout.over));
    match layout.panes[index].frame.filter(|_| on_desk) {
        Some(_) if layout.fills(index) => desk.map(|(width, height)| (width, height - FILL_STRIP)),
        Some(frame) => {
            let height = frame.below(layout.over).h - 2. * BORDER - TITLE;
            Some((frame.w - 2. * BORDER, height.max(0.)))
        }
        None => desk.map(|(width, height)| (width, height - TITLE)),
    }
}

pub(in crate::shell) fn strip_name(
    label: &str,
    within: &[String],
    title: Option<&str>,
    filled: bool,
    ink: &super::super::ink::Ink,
) -> AnyElement {
    use super::super::ink::sans;
    let place = (!within.is_empty()).then(|| {
        crate::a11y::said_otherwise(sans(400, 12.5))
            .text_color(ink.muted)
            .min_w_0()
            .truncate()
            .child(format!("{} /", within.join(" / ")))
    });
    let name = |first: Div, title: &str, second: Div| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(first.flex_shrink_0().child(label.to_owned()))
            .children(place)
            .child(second.min_w_0().truncate().child(title.to_owned()))
            .into_any_element()
    };
    match (filled, title) {
        (false, Some(title)) => name(
            sans(500, 13.).text_color(ink.ink),
            title,
            sans(400, 12.5).text_color(ink.muted),
        ),
        (_, None) => sans(500, 13.)
            .flex_shrink_0()
            .text_color(ink.ink)
            .child(label.to_owned())
            .into_any_element(),
        (true, Some(title)) => name(
            sans(400, 13.).text_color(ink.muted),
            title,
            sans(500, 13.).text_color(ink.ink),
        ),
    }
}

struct Drawn(layout::Layout);

struct Measured {
    desk: (f32, f32),
    over: f32,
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
    pub(in crate::shell) holding: Option<pane_hold::Holding>,
    pub(in crate::shell) drag: Option<pane_drag::Drag>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<Drawn> for PaneLayer {}

impl PaneLayer {
    /// Settings where it stands in a window of its own: a test's way to its fields.
    #[cfg(test)]
    pub(in crate::shell) fn settings(&self, cx: &gpui_kit::App) -> Option<Entity<OverlayLayer>> {
        self.views
            .values()
            .find_map(|view| match &view.read(cx).body {
                Body::Settings(settings) => Some(settings.clone()),
                _ => None,
            })
    }

    #[allow(clippy::too_many_arguments, reason = "one layer, one window")]
    pub(in crate::shell) fn new(
        app: Entities,
        key: WindowKey,
        kind: WindowKind,
        own: WindowEntities,
        root: FocusHandle,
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
            cx.subscribe_in(
                &cx.entity(),
                window,
                |this, _, drawn: &Drawn, window, cx| this.drawn(&drawn.0, window, cx),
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
            holding: None,
            drag: None,
            _subscriptions: subscriptions,
        };
        this.reconcile(window, cx);
        this
    }

    pub(in crate::shell) fn layout(&self, cx: &App) -> layout::Layout {
        self.desk.read(cx).get().clone()
    }

    fn reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.layout(cx);
        let here = |instance: &u64| layout.panes.iter().any(|pane| pane.instance == *instance);
        self.pane_keys.retain(|instance, _| here(instance));
        let views_before = self.views.len();
        self.views.retain(|instance, _| here(instance));
        let unread_before = std::mem::replace(&mut self.unread, layout.unread());
        let mut views_moved =
            (views_before != self.views.len()) | (unread_before != layout.unread());
        let desk_keys = self.overlays.read(cx).get().is_none() && layout.held.is_none();
        for (index, pane) in layout.panes.iter().enumerate() {
            let seat = self.seats.read(cx).seat(pane.instance);
            if let Some(seat) = &seat {
                let keys_free = desk_keys && layout.front() == Some(index);
                seat.update(cx, |seat, cx| seat.set_keys_free(keys_free, cx));
            }
            match self.views.get(&pane.instance) {
                Some(view) if seat.is_some() && view.read(cx).body.awaits_seat() => {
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
            let (app, key, kind, desk) = (self.app.clone(), self.key, self.kind, self.desk.clone());
            let (help, dark) = (self.help.clone(), self.dark.clone());
            let stands = self.stands.clone();
            let (layer, desk_window) = (cx.weak_entity(), self.window.clone());
            let (program, instance) = (pane.program, pane.instance);
            let slices = self.panes.update(cx, |panes, cx| panes.of(instance, cx));
            let view = cx.new(|cx| {
                let strip = cx.new(|cx| {
                    Strip::new(
                        key,
                        kind,
                        &app,
                        &slices.strip,
                        layer.clone(),
                        desk_window.clone(),
                        cx,
                    )
                });
                let body = match seat {
                    Some(seat) => Body::Seat(Observed::new(&seat, cx)),
                    None if program == layout::HELP => {
                        Body::Help(cx.new(|cx| HelpPane::new(&help, key, cx)))
                    }
                    None if program == layout::MEMORY => {
                        Body::Memory(cx.new(|cx| MemoryPane::new(&app, &dark, key, cx)))
                    }
                    None if program == layout::SETTINGS => {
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
                    None if program == layout::HALO_LOG => {
                        Body::HaloLog(cx.new(|cx| HaloLogPane::new(&app, &dark, window, cx)))
                    }
                    None if program == layout::ARTIFACT => Body::Artifact(cx.new(|cx| {
                        ArtifactPane::new(&app, &desk, &slices.showing, &dark, key, instance, cx)
                    })),
                    None if pane.is_view() => Body::Missing,
                    None => Body::Empty(cx.new(|cx| {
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
                    stands,
                    strip,
                    key,
                    kind,
                    layer,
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

    fn drawn(&mut self, shown: &layout::Layout, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.layout(cx);
        if *shown != layout {
            return;
        }
        let moved = self.front_pane_or_layout_changed(&layout, cx);
        self.sync_hold(&layout, window, cx);
        for index in layout.stacking() {
            let pane = &layout.panes[index];
            let focused = layout.front() == Some(index);
            self.pane_focus(pane.instance, focused && moved, window, cx);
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
        let holding = self.holding.is_some();
        let Some((own, last)) = self.pane_keys.get_mut(&instance) else {
            return;
        };
        if own.contains_focused(window, cx) && !holding {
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

    fn measured(&self, bounds: Bounds<Pixels>, cx: &App) -> Option<Measured> {
        let desk = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let over = self.stands.tall();
        let layout = self.desk.read(cx).get();
        let moved = (layout.desk, layout.over) != (Some(desk), over);
        let unseeded = self.kind == WindowKind::Console && !layout.initialized;
        (moved || unseeded).then_some(Measured { desk, over })
    }

    fn shown(
        desk: &Entity<Desk>,
        windows: &Entity<Windows>,
        console: Option<WindowKey>,
        size: Measured,
        cx: &mut App,
    ) {
        desk.update(cx, |desk, cx| {
            desk.stand_over(size.over, cx);
            desk.resize(size.desk, cx);
        });
        let Some(console) = console.filter(|_| !desk.read(cx).get().initialized) else {
            return;
        };
        if let Some(program) = windows.read(cx).last_shown_in(console) {
            desk.update(cx, |desk, cx| desk.seed(program, cx));
        }
    }
}

impl Render for PaneLayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.panes", 1);
        let layout = self.layout(cx);
        if layout
            .panes
            .iter()
            .all(|pane| self.views.contains_key(&pane.instance))
        {
            cx.emit(Drawn(layout.clone()));
        }
        let this = cx.entity();
        let (measure, desk, windows) = (this.clone(), self.desk.clone(), self.app.windows.clone());
        let console = self.kind == WindowKind::Console;
        let seeded = console.then_some(self.key);
        let canvas = canvas(
            move |bounds, window, cx| {
                if let Some(size) = measure.read(cx).measured(bounds, cx) {
                    window
                        .on_next_frame(move |_, cx| Self::shown(&desk, &windows, seeded, size, cx));
                }
            },
            move |bounds, _, window, _| {
                pane_drag::raise(this.clone(), bounds, window);
                pane_drag::follow(this, window);
            },
        )
        .absolute()
        .size_full();
        let tall = px(self.stands.tall());
        let page = || div().absolute().left_0().right_0().bottom_0().top(tall);
        let on_the_desk = layout.stacking();
        if on_the_desk.is_empty() {
            return div()
                .relative()
                .size_full()
                .child(canvas)
                .child(
                    page().child(
                        AnyView::from(self.empty_desk.clone())
                            .cached(StyleRefinement::default().size_full()),
                    ),
                )
                .into_any_element();
        }
        let some_left_out = on_the_desk.len() < layout.panes.len();
        let says_why = layout.unread() && (console || some_left_out);
        let why = says_why.then(|| {
            AnyView::from(self.empty_desk.clone())
                .cached(StyleRefinement::default().absolute().size_full())
        });
        let views = on_the_desk
            .into_iter()
            .filter(|&index| !layout.covered(index))
            .enumerate()
            .filter_map(|(rank, index)| {
                let view = self.views.get(&layout.panes[index].instance)?;
                Some(crate::render::deferred::clipped(
                    view.clone().into_any_element(),
                    rank,
                ))
            });
        div()
            .relative()
            .size_full()
            .child(canvas)
            .child(
                page()
                    .id("panes")
                    .overflow_hidden()
                    .children(why)
                    .children(views),
            )
            .into_any_element()
    }
}

pub(in crate::shell) fn seat_element(entity: &Entity<Seat>, cx: &App) -> AnyElement {
    let seat = entity.read(cx);
    crate::perf::count(
        crate::perf::Key::View {
            program: seat.program(),
            instance: seat.instance(),
        },
        "draws",
        1,
    );
    match (seat.standin(), seat.tree()) {
        (Some(standin), _) => standin.element(entity.clone(), cx),
        (None, Some(tree)) => {
            let mut context = KeyContext::default();
            context.set("ducktape_view", format!("view{}", seat.instance()));
            let drawn = div()
                .id(seat.ax_mark())
                .key_context(context)
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .overflow_x_scroll()
                .child(
                    div()
                        .size_full()
                        .min_w(px(seat.min_width()))
                        .occlude()
                        .child(crate::render::seated(tree)),
                );
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(seat.notice().element(entity.clone(), cx))
                .child(drawn)
                .into_any_element()
        }
        (None, None) => div().size_full().into_any_element(),
    }
}

/// What a pane shows: its seat's tree or standin, the app's own Help, an
/// artifact, Settings, or an empty window's finder, each a cached view of its
/// own; or debug mode's Memory window, uncached, so it reads on every frame
/// the window draws.
enum Body {
    Seat(Observed<Seat>),
    Empty(Entity<EmptyPane>),
    Help(Entity<HelpPane>),
    Memory(Entity<MemoryPane>),
    Artifact(Entity<super::ArtifactPane>),
    Settings(Entity<OverlayLayer>),
    HaloLog(Entity<HaloLogPane>),
    /// A view pane whose seat is not there yet: nothing, until `Seats` says.
    Missing,
}

impl Body {
    fn awaits_seat(&self) -> bool {
        matches!(self, Body::Missing)
    }
}

pub(in crate::shell) struct PaneView {
    key: WindowKey,
    kind: WindowKind,
    drawn: Observed<Derived<PaneDrawn>>,
    stands: Stands,
    strip: Entity<Strip>,
    layer: WeakEntity<PaneLayer>,
    own: FocusHandle,
    body: Body,
}

impl PaneView {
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
            Body::Artifact(artifact) => AnyView::from(artifact.clone())
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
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

    pub(in crate::shell) fn hold(
        &self,
        index: usize,
        sides: pane_drag::Sides,
        at: Point<Pixels>,
        cx: &mut App,
    ) {
        let _ = self
            .layer
            .update(cx, |layer, cx| layer.hold(index, sides, at, cx));
    }

    fn place(
        &self,
        drawn: &PaneDrawn,
        contents: Vec<AnyElement>,
        ink: &super::super::ink::Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let PaneDrawn {
            index,
            frame,
            focused,
            multi,
            on_desk,
            filled,
            ..
        } = *drawn;
        let held = on_desk && drawn.held;
        let window = window_name(&drawn.label, drawn.program, Tongue::of(cx));
        let body = div()
            .id("pane")
            .debug_selector(move || format!("pane/{index}"))
            .flex()
            .flex_col()
            .bg(ink.bg)
            .overflow_hidden()
            .control_known_as(format!("pane/{index}").into(), Role::Group, window);
        match frame.filter(|_| on_desk) {
            None => body.size_full().children(contents).into_any_element(),
            Some(_) if filled => body
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(contents)
                .into_any_element(),
            Some(frame) => {
                let over = self.stands.tall();
                let frame = frame.below(over);
                let grab = layout::GRAB;
                let inner = body
                    .occlude()
                    .absolute()
                    .left(px(grab))
                    .top(px(grab))
                    .w(px(frame.w))
                    .h(px(frame.h))
                    .border_1()
                    .border_color(match focused && multi {
                        true => ink.ink,
                        false => ink.strong,
                    })
                    .when(focused, |pane| pane.shadow_lg())
                    .when(!focused, |pane| pane.shadow_sm())
                    .children(contents)
                    .when(held, |pane| {
                        pane.child(
                            div()
                                .absolute()
                                .size_full()
                                .shadow(vec![crate::a11y::ring(ink.ink)]),
                        )
                    });
                div()
                    .absolute()
                    .left(px(frame.x - grab))
                    .top(px(frame.y - over - grab))
                    .w(px(frame.w + 2. * grab))
                    .h(px(frame.h + 2. * grab))
                    .child(inner)
                    .children(self.grips(index, cx))
                    .into_any_element()
            }
        }
    }
}

impl Render for PaneView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.drawn.read(cx).get().clone();
        if !drawn.here {
            return div().into_any_element();
        }
        let index = drawn.index;
        if crate::perf::on() {
            crate::perf::count(
                crate::perf::Key::Window(self.key),
                crate::runtime::intern(&format!("renders.pane.{index}")),
                1,
            );
        }
        let ink = super::super::ink::Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        let held = drawn.held && self.kind == WindowKind::Console;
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
                    view.aria_keyshortcuts(chord_label(&(index + 1).to_string()))
                })
                .when(held, |view| {
                    view.key_context("hold")
                        .on_key_down(cx.listener(move |this, event, _, cx| {
                            let _ = this
                                .layer
                                .update(cx, |layer, cx| layer.held_key(index, event, cx));
                        }))
                        .child(
                            crate::a11y::live(
                                div().id("hold-say"),
                                Role::Status,
                                accesskit::Live::Polite,
                                drawn.hold_words.clone(),
                            )
                            .absolute()
                            .size(px(1.))
                            .overflow_hidden(),
                        )
                })
                .track_focus(&self.own))
            .flex_1()
            .min_h_0()
            .w_full()
            .child(view);
        let filled = drawn.filled;
        let strip = match drawn.strip_grows {
            true => self.strip.clone().into_any_element(),
            false => AnyView::from(self.strip.clone())
                .cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(if filled { FILL_STRIP } else { TITLE }))
                        .flex_shrink_0(),
                )
                .into_any_element(),
        };
        self.place(&drawn, vec![strip, view.into_any_element()], &ink, cx)
    }
}

pub(in crate::shell) struct Strip {
    key: WindowKey,
    kind: WindowKind,
    layer: WeakEntity<PaneLayer>,
    window: WeakEntity<WindowRoot>,
    drawn: Observed<Derived<StripDrawn>>,
    notifications: Entity<Notifications>,
    prefs: Entity<Slice<Prefs>>,
    os_title: String,
}

#[derive(Clone, Copy)]
enum PaneAction {
    Split,
    Restore,
    PopOut,
    PopIn,
    Close,
    CopyLink,
    Back,
}

impl PaneAction {
    fn is_of_one_window(self) -> bool {
        match self {
            Self::PopOut | Self::PopIn | Self::Close | Self::CopyLink => true,
            Self::Split | Self::Restore | Self::Back => false,
        }
    }

    fn parts(
        self,
        label: &str,
        program: &str,
        t: Tongue,
    ) -> (&'static str, Words, gpui_kit::assets::IconName) {
        use gpui_kit::assets::IconName;
        let window = window_name(label, program, t);
        match self {
            Self::Split => (
                "split",
                t.says(
                    format!("Open another {window}"),
                    format!("{window} 하나 더 열기"),
                ),
                IconName::Plus,
            ),
            Self::Restore => (
                "restore",
                t.says("Put every window back", "모든 창 제자리로"),
                IconName::WindowRestore,
            ),
            Self::PopOut => (
                "popout",
                t.says(
                    format!("Open {label} in a new window"),
                    format!("{label}을(를) 새 창으로 열기"),
                ),
                IconName::SquareArrowOutUpRight,
            ),
            Self::PopIn => (
                "popin",
                t.says(
                    format!("Move {label} to the main window"),
                    format!("{label}을(를) 기본 창으로 옮기기"),
                ),
                IconName::ArrowDownLeft,
            ),
            Self::Close => (
                "close",
                t.says(format!("Close {window}"), format!("{window} 닫기")),
                IconName::X,
            ),
            Self::CopyLink => (
                "copy-link",
                t.says(
                    format!("Copy link to {label}"),
                    format!("{label} 링크 복사"),
                ),
                IconName::Link,
            ),
            Self::Back => ("back", t.says("Back", "뒤로"), IconName::ArrowLeft),
        }
    }
}

impl Strip {
    fn new(
        key: WindowKey,
        kind: WindowKind,
        app: &Entities,
        drawn: &Entity<Derived<StripDrawn>>,
        layer: WeakEntity<PaneLayer>,
        window: WeakEntity<WindowRoot>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            key,
            kind,
            layer,
            window,
            drawn: Observed::new(drawn, cx),
            notifications: app.notifications.clone(),
            prefs: app.prefs.clone(),
            os_title: String::new(),
        }
    }

    fn pane_message(&self, message: PaneMessage, window: &mut Window, cx: &mut App) {
        let _ = self
            .window
            .update(cx, |desk, cx| desk.pane_message(message, window, cx));
    }

    fn link_of(&self, index: usize, cx: &App) -> Option<String> {
        let root = self.window.upgrade()?;
        let root = root.read(cx);
        let chain = &root.app.session.read(cx).get().chain;
        let panes = &root.desk.read(cx).get().panes;
        panes.get(index).and_then(|pane| pane.link(chain))
    }

    fn hold(&self, index: usize, sides: pane_drag::Sides, at: Point<Pixels>, cx: &mut App) {
        let _ = self
            .layer
            .update(cx, |layer, cx| layer.hold(index, sides, at, cx));
    }

    fn pane_button(
        &self,
        index: usize,
        program: &'static str,
        action: PaneAction,
        ink: &super::super::ink::Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use super::super::ink::{Copies, done_for_a_moment, icon};
        let hover = ink.surface;
        let drawn = self.drawn.read(cx).get();
        let (id, name, glyph) = action.parts(&drawn.label, program, Tongue::of(cx));
        let tip = super::super::ink::tip(name.clone());
        let name = match (action.is_of_one_window(), &drawn.title) {
            (true, Some(title)) => Words::joined([name, Words::as_is(title.clone())], ", "),
            _ => name,
        };
        let (id, known_as) = (SharedString::from(id), format!("pane/{index}/{id}"));
        let [back, _] = super::super::keys::step_labels();
        let chord = matches!(action, PaneAction::Back).then_some(back);
        let glyph = gpui_kit::component::Icon::new(glyph).size(px(18.));
        let copies = matches!(action, PaneAction::CopyLink).then(|| Copies::of(&id, window, cx));
        let glyph = match &copies {
            Some(copies) => {
                let done = icon("icons/check.svg", ink.ok).size(px(18.));
                done_for_a_moment(copies.times(cx), div().child(done), div().child(glyph))
            }
            None => div().child(glyph),
        };
        crate::a11y::keyboard(
            div()
                .id(id)
                .tooltip(tip)
                .control_known_as(known_as.into(), Role::Button, name)
                .when_some(chord, |button, chord| button.aria_keyshortcuts(chord))
                .size(px(28.))
                .text_color(ink.muted)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let message = match action {
                        PaneAction::Split => PaneMessage::Split(program),
                        PaneAction::Restore => PaneMessage::Fill,
                        PaneAction::Close => PaneMessage::Close(index),
                        PaneAction::PopOut => PaneMessage::PopOut { index, at: None },
                        PaneAction::PopIn => PaneMessage::PopIn,
                        PaneAction::Back => PaneMessage::Back,
                        PaneAction::CopyLink => {
                            let link = this.link_of(index, cx);
                            if let Some((copies, link)) = copies.as_ref().zip(link) {
                                copies.copy(link, cx)
                            }
                            return;
                        }
                    };
                    this.pane_message(message, window, cx);
                }))
                .child(glyph),
            ink.ink,
        )
    }

    fn title_bar(
        &self,
        ink: &super::super::ink::Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self.drawn.read(cx).get().clone();
        let StripDrawn {
            index,
            focused,
            leads_back,
            on_desk,
            filled,
            program,
            pops_out,
            links,
            headless,
            ..
        } = shown;
        let console = self.kind == WindowKind::Console;
        let controls = div()
            .flex()
            .items_center()
            .gap(px(if filled { 8. } else { 2. }))
            .when(links, |strip| {
                strip.child(self.pane_button(index, program, PaneAction::CopyLink, ink, window, cx))
            })
            .when(console, |strip| {
                strip.child(self.pane_button(index, program, PaneAction::Split, ink, window, cx))
            })
            .when(filled, |strip| {
                strip.child(self.pane_button(index, program, PaneAction::Restore, ink, window, cx))
            })
            .when(console && pops_out, |strip| {
                strip.child(self.pane_button(index, program, PaneAction::PopOut, ink, window, cx))
            })
            .when(!console, |strip| {
                strip.child(self.pane_button(index, program, PaneAction::PopIn, ink, window, cx))
            })
            .child(self.pane_button(index, program, PaneAction::Close, ink, window, cx));
        let lights = theme::traffic_lights(window).filter(|_| !on_desk);
        let tools = (!console && headless && index == 0)
            .then(|| self.window.upgrade())
            .flatten()
            .and_then(|root| root.read(cx).chrome.clone())
            .map(gpui_kit::AnyView::from);
        let handle = lights.is_some();
        let back = leads_back.then(|| {
            self.pane_button(index, program, PaneAction::Back, ink, window, cx)
                .into_any_element()
        });
        let (height, left, right) = match filled {
            true => (FILL_STRIP, 16., 4.),
            false => (TITLE, lights.unwrap_or(12.), 2.),
        };
        div()
            .id("strip")
            .h(px(height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(left))
            .pr(px(right))
            .border_b_1()
            .border_color(ink.line)
            .bg(match focused && !filled {
                true => ink.surface,
                false => ink.bg,
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    match (on_desk, event.click_count) {
                        (true, 2) => this.pane_message(PaneMessage::Fill, window, cx),
                        (true, _) if filled => {}
                        (true, _) => this.hold(index, pane_drag::Sides::NONE, event.position, cx),
                        (false, 2) if handle => window.titlebar_double_click(),
                        (false, _) if handle => window.start_window_move(),
                        (false, _) => {}
                    }
                }),
            )
            .children(back)
            .when(on_desk || handle, |title| {
                let title_said = shown.title.as_deref().unwrap_or_default();
                let said = std::iter::once(&*shown.label)
                    .chain(shown.within.iter().map(String::as_str))
                    .chain(Some(title_said).filter(|said| !said.is_empty()));
                let said = Words::as_is(said.collect::<Vec<_>>().join(", "));
                let known_as = format!("pane/{index}/title");
                let named = div().id("title").min_w_0();
                title.child(
                    crate::a11y::read_as_known(named, known_as.into(), said).child(strip_name(
                        &shown.label,
                        &shown.within,
                        shown.title.as_deref(),
                        filled,
                        ink,
                    )),
                )
            })
            .child(div().flex_1().min_w_0())
            .children(tools)
            .child(controls)
            .into_any_element()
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
        let name = self.drawn.read(cx).get().label.clone();
        let at = crate::runtime::slug(program);
        let (notifications, prefs) = (self.notifications.clone(), self.prefs.clone());
        let button = |id: &str, text: Words, filled: bool, answer: Box<dyn Fn(&mut App)>| {
            bar_button(format!("notify-ask/{at}/{id}"), text, filled, ink, answer)
        };
        bar(
            format!("notify-ask/{at}"),
            Tongue::of(cx).says(
                format!("{name} wants to show desktop notifications"),
                format!("{name}에서 데스크톱 알림을 보내려고 합니다"),
            ),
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
                .child(
                    sans(500, 14.)
                        .text_color(ink.ink)
                        .child(Tongue::of(cx).says(
                            format!("{name} wants to show desktop notifications"),
                            format!("{name}에서 데스크톱 알림을 보내려고 합니다"),
                        )),
                ),
        )
        .child(button("allow", t.says("Allow", "허용"), true, {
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
            t.says("Not now", "나중에"),
            false,
            Box::new(move |cx| {
                notifications.update(cx, |notifications, cx| notifications.not_now(program, cx))
            }),
        ))
        .into_any_element()
    }
}

fn window_name(label: &str, program: &str, t: Tongue) -> Words {
    match program {
        layout::EMPTY => t.says("empty window", "빈 창"),
        _ => t.says(format!("{label} window"), format!("{label} 창")),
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
    use super::super::ink::{sans, tall};
    crate::a11y::keyboard(
        sans(500, 14.)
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
        ink.ring(filled),
    )
    .into_any_element()
}

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.drawn.read(cx).get().clone();
        let StripDrawn {
            here,
            index,
            program,
            asking,
            dark,
            ..
        } = shown;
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
        if self.kind != WindowKind::Console {
            let name = match &shown.title {
                Some(title) => format!("{} — {title}", shown.label),
                None => shown.label.to_string(),
            };
            if name != self.os_title {
                window.set_window_title(&name);
                self.os_title = name;
            }
        }
        let ink = super::super::ink::Ink::of(ducktape_host::theme::chosen(cx), dark);
        let title = self.title_bar(&ink, window, cx);
        let asking = asking.then(|| self.permission_bar(program, &ink, cx));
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
