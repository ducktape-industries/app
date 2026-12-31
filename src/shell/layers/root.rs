//! The root view of one OS window: thin, uncached, laying the window's
//! layers out as siblings. On the desk: the chrome (`Chrome`, console
//! only; the bar across the top, or the sidebar down the left),
//! the panes (`PaneLayer`), the view that stays over every screen (`OverAllLayer`, console
//! only), the dialog open over them (`OverlayLayer`) and what a
//! person carries over all of it (`CarriedLayer`, console only). Before the desk the console draws its
//! launcher screen (`LauncherLayer`) and the figure over the well that
//! screen lays out, and over it, for whoever opens the app for the first time, the
//! intro (`ducktape_host::intro`). What the window says (`Notices`) stands over the desk or
//! the launcher, which begins under it. The console the app opens with has its
//! network's logo, or the app's mark, over it, on its way to where it stands (`render::OpeningMark`).
//! Once the network in use is over, its end stands there in place of all of it but the networks (`ended.rs`).
//! Every cached layer under it hits while nothing it observes moved (P6).
//!
//! The root holds what is the window's own and not a layer's: its focus
//! (the keys' fallback), the key context the keymap reads, the actions a
//! window answers (`keys.rs`), the pane messages the layers send through
//! it (`panes.rs`), and the switch timer.

use super::super::entities::{
    Derived, Desk, EndedDrawn, Entities, KeyStep, Observed, Overlay, Overlays, Raised, RootDrawn,
    Slice, Stands,
};
use super::super::layouts::DrawnLayout;
use super::super::spin::Spin;
use super::super::spoken::Voice;
use super::super::title_bar::TitleBar;
use super::super::{WindowKey, WindowKind, ink, layout, theme};
use super::{
    BAR, CarriedLayer, Chrome, Column, LauncherLayer, NETWORK_RAIL, Notices, OverAllLayer,
    OverlayLayer, PaneLayer, TITLE, chrome_inset, sidebar_width_of,
};
use crate::a11y::Named as _;
use crate::render::deferred::HOST_BAND;
use ducktape_host::intro::{Intro, Step};
use ducktape_host::render::OpeningMark;
use ducktape_host::session::TextSize;
use gpui_kit::{
    AnyView, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _,
    Render, StyleRefinement, Styled as _, Subscription, Window, deferred, div, px,
};

/// The gpui view at the root of one OS window.
pub(in crate::shell) struct WindowRoot {
    /// The app's entities: every layer draws from them and every control
    /// calls into them.
    pub(in crate::shell) app: Entities,
    pub(in crate::shell) key: WindowKey,
    pub(in crate::shell) kind: WindowKind,
    /// This window's panes (`Windows::own`).
    pub(in crate::shell) desk: Entity<Desk>,
    /// What the root lays out and keys by: the screen, an open dialog, the ink, the chrome's side.
    pub(in crate::shell) drawn: Observed<Derived<RootDrawn>>,
    /// What is open over the desk, for the keys to open and close.
    pub(in crate::shell) overlays: Entity<Overlays>,
    /// The sidebar or the bar, and its menus (the console only).
    pub(in crate::shell) chrome: Option<Entity<Chrome>>,
    /// The panes, drawn: one `PaneView` per pane, the keys' handoff between
    /// them, the lines between their places.
    pub(in crate::shell) panes: Entity<PaneLayer>,
    /// The view that stays over every screen (the console only).
    pub(super) over_all: Option<Entity<OverAllLayer>>,
    carried: Option<Entity<CarriedLayer>>,
    pub(in crate::shell) overlay_layer: Option<Entity<OverlayLayer>>,
    /// The launcher screens (the console only).
    launcher: Option<Entity<LauncherLayer>>,
    /// What the first opening shows over the launcher, with what is heard of it.
    intro: Option<(Entity<Intro>, Subscription)>,
    opening: Option<OpeningMark>,
    notices: Notices,
    title_bar: TitleBar,
    stands: Stands,
    voice: Entity<Voice>,
    /// The handle the box a bar menu's card hangs from holds the keys by
    /// (`Chrome`'s; the console only).
    menu: Option<FocusHandle>,
    /// A pane or window switch under way: started where it was asked for,
    /// ended on the frame after the one that shows it (docs/perf/shell.md).
    switching: Option<crate::perf::Timer>,
    pub(in crate::shell) focus: FocusHandle,
    held: crate::a11y::HeldKeys,
    text_size_hovered: Entity<Slice<bool>>,
    past_the_end_of: Option<String>,
    _subscriptions: [Subscription; 8],
}

impl WindowRoot {
    /// A window of `kind`, focused on its own root (so the first Tab
    /// reaches the first control). Its own entities are `Windows`' (made
    /// as the window was asked for), and so is the network it draws: the
    /// console may move to another before its window stands.
    pub(in crate::shell) fn new(
        app: Entities,
        key: WindowKey,
        kind: WindowKind,
        figure_so_far: Option<Entity<Spin>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        window.set_zoom(ducktape_host::session::window_zoom(cx), cx);
        let own = app
            .windows
            .read(cx)
            .own(key)
            .expect("a window's entities are made as it is asked for")
            .clone();
        let app = app.on(&own.net);
        let (desk, overlays) = (own.desk.clone(), own.overlays.clone());
        let drawn = Observed::new(&own.root, cx);
        let measures = {
            let (width, desk, drawn) = (own.window_width.clone(), desk.clone(), own.root.clone());
            move |window: &Window, cx: &mut gpui_kit::App| {
                let now = window.viewport_size().width.into();
                width.update(cx, |width, cx| {
                    width.set(now, cx);
                });
                tells_the_desk(&desk, kind, &drawn, window, cx);
            }
        };
        measures(window, cx);
        let console = kind == WindowKind::Console;
        let view = matches!(kind, WindowKind::View(_));
        let menus = console || view || kind == WindowKind::Dialog(Overlay::Network);
        let chrome = menus.then(|| {
            let (app, this) = (app.clone(), cx.weak_entity());
            cx.new(|cx| Chrome::new(app, key, &own, this, window, cx))
        });
        let menu = chrome.as_ref().map(|chrome| chrome.read(cx).menu.clone());
        let dialogs = Self::has_dialogs(&app, key, kind, &drawn, cx);
        let overlay_layer = dialogs.then(|| {
            let (app, menu) = (
                app.clone(),
                menu.clone().unwrap_or_else(|| cx.focus_handle()),
            );
            cx.new(|cx| OverlayLayer::new(app, key, &own, menu, window, cx))
        });
        let first = console
            && app
                .windows
                .update(cx, |windows, _| windows.is_the_first(key));
        let opening = first.then(|| OpeningMark::new(own.landing.clone()));
        let launcher =
            console.then(|| cx.new(|cx| LauncherLayer::new(&app, key, figure_so_far, window, cx)));
        let title = theme::traffic_lights(window).map_or(px(0.), |_| px(BAR));
        let intro = launcher
            .as_ref()
            .and_then(|_| Intro::waiting(&app.prefs, &own.net.screen, title, window, cx))
            .map(|intro| {
                let heard = cx.subscribe_in(&intro, window, Self::intro_steps);
                (intro, heard)
            });
        let notices = Notices::new(&app, key, &own, cx);
        let stands = own.stands.clone();
        let voice = cx.new(|cx| Voice::new(window, cx));
        let panes = {
            let (app, this) = (app.clone(), cx.weak_entity());
            let keys = (focus.clone(), menu.clone());
            cx.new(|cx| PaneLayer::new(app, key, kind, own.clone(), keys, this, window, cx))
        };
        let over_all = console.then(|| cx.new(|cx| OverAllLayer::new(&app, &own, window, cx)));
        let carried = console.then(|| {
            let (over, this) = (panes.read(cx).for_what_is_carried(), cx.weak_entity());
            cx.new(|cx| CarriedLayer::new(&app, key, &own, over, this, window, cx))
        });
        window.rest_keys_on(&focus);
        let subscriptions = [
            // a switch to this window is timed to the frame that shows it
            // (`Windows` hears the activation too: the front, the hold)
            cx.observe_window_activation(window, move |this: &mut Self, window, _| {
                if window.is_window_active() {
                    this.start_switch();
                }
            }),
            cx.on_focus_lost(window, |this, window, cx| this.focus_lost(window, cx)),
            cx.observe_window_bounds(window, move |_, window, cx| measures(window, cx)),
            cx.observe_in(&app.windows, window, |this, _, window, cx| {
                this.follow_its_window(window, cx);
                this.dialogs_follow(window, cx);
            }),
            cx.observe_in(&own.root, window, move |this, drawn, window, cx| {
                this.dialogs_follow(window, cx);
                let desk = this.desk.clone();
                window.defer(cx, move |window, cx| {
                    tells_the_desk(&desk, kind, &drawn, window, cx)
                });
            }),
            cx.observe_global_in::<TextSize>(window, Self::follow_text_size),
            cx.observe_in(&own.text_size_hovered, window, |this, _, window, cx| {
                this.follow_text_size(window, cx)
            }),
            cx.subscribe(&app.windows, move |this, _, raised: &Raised, cx| {
                if raised.window == key {
                    this.start_switch();
                    cx.notify();
                }
            }),
        ];
        Self {
            key,
            kind,
            desk,
            drawn,
            overlays,
            chrome,
            panes,
            over_all,
            carried,
            overlay_layer,
            launcher,
            intro,
            opening,
            notices,
            title_bar: TitleBar::default(),
            stands,
            voice,
            menu,
            switching: None,
            focus,
            held: Default::default(),
            app,
            text_size_hovered: own.text_size_hovered,
            past_the_end_of: None,
            _subscriptions: subscriptions,
        }
    }

    fn intro_steps(
        &mut self,
        _: &Entity<Intro>,
        step: &Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            Step::Uncovered => self.focus.focus(window, cx),
            Step::Gone => self.intro = None,
        }
        cx.notify();
    }

    /// Whether this window has dialogs over it now: a view's own window only while one is open.
    fn has_dialogs(
        app: &Entities,
        key: WindowKey,
        kind: WindowKind,
        drawn: &Observed<Derived<RootDrawn>>,
        cx: &gpui_kit::App,
    ) -> bool {
        let is_of_a_view = matches!(kind, WindowKind::View(_));
        let stands_for_the_console = app.windows.read(cx).console() == Some(key);
        !is_of_a_view | stands_for_the_console | drawn.read(cx).get().dialog
    }

    fn dialogs_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialogs = Self::has_dialogs(&self.app, self.key, self.kind, &self.drawn, cx);
        if dialogs == self.overlay_layer.is_some() {
            return;
        }
        let own = self.app.windows.read(cx).own(self.key).cloned();
        self.overlay_layer = own.filter(|_| dialogs).map(|own| {
            let (app, key) = (self.app.clone(), self.key);
            let menu = self.menu.clone().unwrap_or_else(|| cx.focus_handle());
            cx.new(|cx| OverlayLayer::new(app, key, &own, menu, window, cx))
        });
        cx.notify();
    }

    fn follow_text_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let zoom = ducktape_host::session::window_zoom(cx);
        let waits_for_the_pointer = *self.text_size_hovered.read(cx).get();
        let stays = waits_for_the_pointer || zoom == window.zoom();
        if stays {
            return;
        }
        let launcher = self.kind == WindowKind::Console && !self.on_desk(cx);
        let kind = self.kind;
        let laid_out = match kind {
            WindowKind::Dialog(overlay) => Some(super::dialog_size(overlay)),
            WindowKind::Console if launcher => Some(super::LAUNCHER_SIZE),
            _ => None,
        };
        let headless = self.drawn.read(cx).get().layout == DrawnLayout::Headless;
        let control_center = kind == WindowKind::Console && !launcher && headless;
        window.defer(cx, move |window, cx| {
            let by = zoom / window.zoom();
            super::super::windows::zoom(window, zoom, kind, laid_out, cx);
            if control_center {
                super::super::windows::control_center_zoomed(window, by, cx);
            }
        });
    }

    fn follow_its_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = self.app.windows.read(cx).own(self.key);
        let moved_on = own.is_some_and(|own| own.desk != self.desk);
        if !moved_on {
            return;
        }
        let launcher = self.launcher.as_ref();
        let figure = launcher.and_then(|launcher| launcher.read(cx).figure_in_sight(cx));
        *self = Self::new(self.app.clone(), self.key, self.kind, figure, window, cx);
        cx.notify();
    }

    /// A switch asked for: timed from here to the frame after the one that
    /// shows it. One under way already keeps its start.
    pub(in crate::shell) fn start_switch(&mut self) {
        if self.switching.is_none() {
            self.switching = crate::perf::time(crate::perf::Key::Window(self.key), "switch");
        }
    }

    /// On the desk: connected, and past the key and account steps.
    pub(in crate::shell) fn on_desk(&self, cx: &gpui_kit::App) -> bool {
        self.drawn.read(cx).get().on_desk
    }

    /// The desk's own keys reach its windows: the console, on the desk,
    /// with no overlay (Spotlight, a menu, Settings) keeping its keys.
    pub(in crate::shell) fn desk_keys(&self, cx: &gpui_kit::App) -> bool {
        let is_in_sight = self.on_desk(cx) && self.the_end(cx).is_none();
        self.kind == WindowKind::Console && is_in_sight && !self.drawn.read(cx).get().overlaid
    }

    fn the_end(&self, cx: &gpui_kit::App) -> Option<EndedDrawn> {
        let ended = self.drawn.read(cx).get().ended.as_ref()?;
        let is_past =
            self.past_the_end_of.is_some() && self.past_the_end_of == ended.over.network.chain();
        (!is_past).then(|| ended.clone())
    }

    pub(super) fn goes_past_the_end(&mut self, chain: Option<String>, cx: &mut Context<Self>) {
        self.past_the_end_of = chain;
        cx.notify();
    }

    pub(super) fn shows_the_end(&mut self, cx: &mut Context<Self>) {
        self.goes_past_the_end(None, cx);
    }

    /// What ⌘W closes with nothing open over the desk: the focused desk window, when the desk's keys
    /// reach it and it has one; `None` is the app's window (`close_by_key`).
    pub(in crate::shell) fn command_w_pane(&self, cx: &gpui_kit::App) -> Option<usize> {
        let front = self.desk.read(cx).get().front();
        front.filter(|_| self.desk_keys(cx))
    }

    pub(in crate::shell) fn close_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_the_browser_page_itself =
            cfg!(target_arch = "wasm32") && self.kind == WindowKind::Console;
        if !is_the_browser_page_itself {
            super::super::windows::remove(window.window_handle(), cx);
        }
    }

    /// The window's focused element vanished — most often because the
    /// screen it was on gave way to another (Connect → sign-in, sign-in →
    /// recovery phrase, phrase → console, a dialog opening or closing
    /// mid-form). Refocus the window's own root (the same handle a fresh
    /// window starts on) so a keyboard-only reader's next Tab still lands
    /// on the new screen's first control, instead of the window going
    /// silently blurred with no dispatch path for Tab, Enter or Escape to
    /// reach at all.
    ///
    /// What vanished sat in a menu, a dialog or a pane that still shows (a
    /// row it cleared, one menu giving way to the next): the keys stay in
    /// it. In a menu or a dialog they go to the control after where it
    /// stood, else to the one before, and it stays open.
    ///
    /// On the launcher, and where a network's end stands, the keys go on so from any control: such
    /// a screen is read whole, and what is around one is no place to stand.
    ///
    /// gpui says so as it draws, and next tells whoever watches the keys,
    /// so they move at once: a menu they were found outside of would close.
    /// Keys moved then ask for no frame themselves, so this view does.
    fn focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let around = window.focus_lost_restore_target(cx);
        self.keys_go_on(around, window, cx);
        cx.notify();
    }

    fn keys_go_on(
        &mut self,
        around: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(around) = around.filter(|around| *around != self.focus) else {
            self.focus.focus(window, cx);
            return;
        };
        around.focus(window, cx);
        let dialog = (self.overlay_layer.as_ref()).map(|layer| layer.read(cx).modal().clone());
        let is_read_whole = !self.on_desk(cx) || self.the_end(cx).is_some();
        let is_a_screen = (self.kind == WindowKind::Console) & is_read_whole;
        let screen = is_a_screen.then(|| self.focus.clone());
        let holds = |held: &FocusHandle| *held == around || held.contains(&around, window);
        let holders = [self.menu.clone(), dialog, screen];
        let Some(within) = holders.into_iter().flatten().find(holds) else {
            return;
        };
        window.focus_next(cx);
        if !within.contains_focused(window, cx) {
            around.focus(window, cx);
            window.focus_prev(cx);
        }
        if !within.contains_focused(window, cx) {
            within.focus(window, cx);
        }
    }

    /// The console's launcher: a test's way to its fields and figure.
    #[cfg(test)]
    pub(in crate::shell) fn launcher(&self) -> &Entity<LauncherLayer> {
        self.launcher.as_ref().expect("the console has a launcher")
    }

    #[cfg(test)]
    pub(in crate::shell) fn opens(&self) -> bool {
        self.opening.is_some()
    }

    /// The console's dialogs: a test's way to where their keys go.
    #[cfg(test)]
    pub(in crate::shell) fn dialogs(&self) -> &Entity<OverlayLayer> {
        self.overlay_layer
            .as_ref()
            .expect("the console has dialogs")
    }

    /// What is open over this window's desk: a test's way to open or close
    /// it as the bar and the keys do.
    #[cfg(test)]
    pub(in crate::shell) fn overlays(&self) -> Entity<Overlays> {
        self.overlays.clone()
    }

    fn key_step(&self, step: &KeyStep, ink: &ink::Ink, cx: &gpui_kit::App) -> gpui_kit::AnyElement {
        let (windows, net) = (self.app.windows.clone(), self.app.net.clone());
        let signs_in = move |cx: &mut gpui_kit::App| {
            windows.update(cx, |windows, cx| windows.sign_in(&net, cx));
        };
        key_step(step, signs_in, ink, ducktape_host::locale::Tongue::of(cx))
    }

    /// This window's panes (the `Desk` slice).
    pub(in crate::shell) fn layout(&self, cx: &gpui_kit::App) -> layout::Layout {
        self.desk.read(cx).get().clone()
    }
}

impl Render for WindowRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
        let _timed = crate::perf::time(crate::perf::Key::Window(self.key), "frame.render");
        crate::perf::count(crate::perf::Key::Window(self.key), "renders", 1);
        if let Some(switching) = self.switching.take() {
            // next-frame callbacks run once the frame showing the switch
            // was presented: an upper bound, high by one frame interval
            window.on_next_frame(move |_, _| drop(switching));
        }
        let layer = || StyleRefinement::default().absolute().inset_0();
        let the_end = self.the_end(cx);
        let no_desk = the_end.is_some() || !self.on_desk(cx);
        let launcher = self.kind == WindowKind::Console && !self.on_desk(cx) && the_end.is_none();
        // what opens over the window (Settings, ⌘K, a dialog): on the
        // launcher's screens too, where the menu's Settings… and an update
        // notice's click open Settings before any network is joined
        let drawn = self.drawn.read(cx).get().clone();
        let ink = ink::Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        self.opening.take_if(|_| launcher);
        let opening = OpeningMark::over(
            &mut self.opening,
            drawn.mark,
            &drawn.worn,
            ink.bg,
            drawn.motion,
            window,
            cx,
        );
        let wide = sidebar_width_of(drawn.sidebar_width, window);
        let desk = self.kind == WindowKind::Console && !no_desk;
        let control_center = desk && drawn.layout == DrawnLayout::Headless;
        let left = match desk {
            true => chrome_inset(drawn.layout, wide).left,
            false => 0.,
        };
        let column = Column {
            wide: (window.viewport_size().width - px(left)).max(px(0.)),
            lights: theme::traffic_lights(window).filter(|_| !desk || control_center),
        };
        let (stands, tall) = self.notices.standing(column, window, cx).unzip();
        let tall = tall.unwrap_or(0.);
        self.stands.set(tall);
        let over = match self.kind {
            WindowKind::Dialog(_) => layer(),
            _ => layer().top(px(tall)),
        };
        let overlays = self.overlay_layer.clone().map(|layer_view| {
            deferred(AnyView::from(layer_view).cached(over)).with_priority(HOST_BAND)
        });
        let passes =
            (self.notices.passing(cx)).map(|passes| deferred(passes).with_priority(HOST_BAND + 3));
        let below = || div().absolute().left_0().right_0().bottom_0().top(px(tall));
        let under = |page: gpui_kit::AnyElement| {
            let stands =
                stands.map(|stands| div().absolute().top_0().left_0().right_0().child(stands));
            div()
                .relative()
                .size_full()
                .child(page)
                .children(stands)
                .children(passes.map(|passes| below().child(passes)))
        };
        let the_end = the_end.map(|ended| self.end_drawn(&ended, &ink, window, cx));
        let content = match (the_end, launcher, &self.launcher) {
            _ if matches!(self.kind, WindowKind::Dialog(_)) => {
                let menu =
                    (self.chrome.clone()).map(|chrome| div().absolute().inset_0().child(chrome));
                let dialog = div().size_full().children(menu).children(overlays);
                under(below().child(dialog).into_any_element()).into_any_element()
            }
            (Some(the_end), ..) => div()
                .id("console")
                .size_full()
                .child(crate::render::pointer::Layer)
                .child(under(below().child(the_end).into_any_element()))
                .children(overlays)
                .children(opening.map(|opening| deferred(opening).with_priority(HOST_BAND - 1)))
                .into_any_element(),
            (None, true, Some(launcher)) => {
                let intro = self.intro.as_ref().map(|(intro, _)| intro.clone());
                let covered = (intro.as_ref()).is_some_and(|intro| intro.read(cx).covers());
                let launcher = (!covered).then(|| {
                    under(
                        below()
                            .child(AnyView::from(launcher.clone()).cached(layer()))
                            .into_any_element(),
                    )
                });
                div()
                    .size_full()
                    .children(launcher)
                    .children(intro)
                    .children(overlays)
                    .into_any_element()
            }
            _ if control_center => {
                let column = match &drawn.key_step {
                    Some(step) => Some(self.key_step(step, &ink, cx)),
                    None => self.chrome.clone().map(IntoElement::into_any_element),
                };
                div()
                    .id("control-center")
                    .debug_selector(|| "control-center".to_owned())
                    .size_full()
                    .child(crate::render::pointer::Layer)
                    .child(under(below().children(column).into_any_element()))
                    .children(overlays)
                    .children(opening.map(|opening| deferred(opening).with_priority(HOST_BAND - 1)))
                    .into_any_element()
            }
            _ => {
                // the chrome: thin, its parts cached views of their own, its menus
                // hanging from them; across the top, or down the left beside the desk
                let side = drawn.layout == DrawnLayout::Sidebar;
                let console_chrome = self.kind == WindowKind::Console;
                let railed = console_chrome && drawn.layout == DrawnLayout::Bar;
                let chrome = self
                    .chrome
                    .clone()
                    .filter(|_| console_chrome)
                    .map(|chrome| {
                        let room = div().flex_shrink_0();
                        let room = match (side, railed) {
                            (true, _) => room.w(px(NETWORK_RAIL + wide)).h_full(),
                            (false, true) => room.absolute().inset_0(),
                            (false, false) => room.w_full().h(px(BAR)),
                        };
                        room.child(chrome)
                    });
                let desk = match &drawn.key_step {
                    Some(step) => (below().child(self.key_step(step, &ink, cx))).into_any_element(),
                    None => self.panes.clone().into_any_element(),
                };
                let console = div().id("console").size_full().flex();
                let seat = div().id("seat").flex_1();
                let (console, seat) = match (side, railed) {
                    (true, _) => (console.flex_row(), seat.min_w_0().h_full()),
                    (false, true) => (
                        console.flex_row().pt(px(BAR)).pl(px(NETWORK_RAIL)),
                        seat.min_w_0().h_full(),
                    ),
                    (false, false) => (console.flex_col(), seat.min_h_0().w_full()),
                };
                let pointer = match &self.carried {
                    Some(carried) => crate::render::pointer::with_a_hand(carried.read(cx).hand()),
                    None => crate::render::pointer::Layer.into_element(),
                };
                let carried = (self.carried.clone())
                    .map(|carried| deferred(carried).with_priority(HOST_BAND + 4));
                let over_all = self.over_all.clone().filter(|_| drawn.key_step.is_none());
                let over_all = over_all.map(|over_all| {
                    let screens = layer().top(px(BAR));
                    deferred(AnyView::from(over_all).cached(screens)).with_priority(HOST_BAND - 1)
                });
                console
                    .child(pointer)
                    .children(chrome)
                    .child(seat.child(under(desk)))
                    .children(over_all)
                    .children(overlays)
                    .children(opening.map(|opening| deferred(opening).with_priority(HOST_BAND - 1)))
                    .children(carried)
                    .into_any_element()
            }
        };
        let mut root = div();
        root.text_style().font_fallbacks = Some(crate::fonts::fallback_chain());
        root.text_style().font_family = Some(theme::FAMILY_UI.into());
        // the window's root takes the keys whenever nothing inside has them
        // (a screen gave way, a pane moved): named, so assistive technology
        // says where the keys are instead of reading the whole window out
        let root = crate::a11y::Patch::default().keys_fallback().on(root
            .id("desktop-root")
            .role_named_by_id(gpui_kit::Role::Group)
            .aria_label("Ducktape"));
        let title_bar = match self.kind {
            WindowKind::Console => Some(BAR),
            WindowKind::View(_) => Some(TITLE),
            WindowKind::Dialog(_) => None,
        };
        let pressed_twice: fn(&Window) = match launcher {
            true => super::super::windows::double_click_fixed,
            false => Window::titlebar_double_click,
        };
        let title_bar = title_bar.map(|tall| self.title_bar.moves_the_window(tall, pressed_twice));
        let last_time = (self.kind == WindowKind::Console).then(|| {
            let card = self.app.common.last_time.clone();
            let card = ducktape_host::crash::at_the_foot(card, Default::default());
            deferred(card).with_priority(HOST_BAND + 2)
        });
        self.held
            .on(self.on_keys(root, cx))
            .size_full()
            .bg(ink.bg)
            .text_color(ink.ink)
            .track_focus(&self.focus)
            .children(title_bar)
            .child(content)
            .children(last_time)
            .child(self.voice.clone())
    }
}

fn tells_the_desk(
    desk: &Entity<Desk>,
    kind: WindowKind,
    drawn: &Entity<Derived<RootDrawn>>,
    window: &Window,
    cx: &mut gpui_kit::App,
) {
    let hears_as_the_hold_ends = window.holds_its_picture();
    if hears_as_the_hold_ends {
        return;
    }
    let drawn = drawn.read(cx).get();
    let has_a_desk = drawn.on_desk && drawn.layout != DrawnLayout::Headless;
    let (left, top) = match kind {
        WindowKind::View(_) => (0., 0.),
        WindowKind::Console if has_a_desk => {
            let wide = sidebar_width_of(drawn.sidebar_width, window);
            let inset = chrome_inset(drawn.layout, wide);
            (inset.left, inset.top)
        }
        WindowKind::Console | WindowKind::Dialog(_) => return,
    };
    let whole = window.viewport_size();
    let room = |side: gpui_kit::Pixels, chrome: f32| (f32::from(side) - chrome).max(0.);
    let room = (room(whole.width, left), room(whole.height, top));
    desk.update(cx, |desk, cx| desk.resize(room, cx));
}

fn key_step(
    step: &KeyStep,
    signs_in: impl Fn(&mut gpui_kit::App) + 'static,
    ink: &ink::Ink,
    t: ducktape_host::locale::Tongue,
) -> gpui_kit::AnyElement {
    use gpui_kit::InteractiveElement as _;
    let said = match step {
        KeyStep::Opening => say!(t, opening_this_devices_key),
        KeyStep::Locked { network } => say!(t, network_locked, network),
    };
    let opening = *step == KeyStep::Opening;
    let mark = opening.then(|| ink::spinner("key-opening/mark", ink.muted));
    let next = opening.then(|| ink::words("key-opening/next", say!(t, if_system_shows_no_prompt)));
    div()
        .id("key-opening")
        .size_full()
        .flex()
        .flex_col()
        .gap(px(16.))
        .items_center()
        .justify_center()
        .text_color(ink.muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(ink::status("key-opening/said", said))
                .children(mark),
        )
        .children(next)
        .child(ink::button(
            "unlock",
            say!(t, unlock),
            ink::Kind::Primary,
            signs_in,
            false,
            ink,
        ))
        .into_any_element()
}
