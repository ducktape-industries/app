//! What opens over a window on a scrim (the console's desk, a pop-out's
//! view), or alone in a dialog window of its own: ⌘K's Spotlight
//! (`spotlight.rs`), Settings (`settings.rs`) and "Add a device…"
//! (`approve.rs`), a cached view of its own over the entities it reads,
//! and with none of them open the ask about opening at login
//! (`open_at_login.rs`). A
//! keystroke in Spotlight's field moves `Spotlight` and draws this layer,
//! and nothing else in the window; what it finds, and whom it can ask, goes
//! to the view that lays the list out (`SpotlightView`), and Enter runs the
//! picked row once the list it was pressed for is drawn.
//!
//! Here the keys go where something opening or closing over the desk
//! sends them, whoever draws it (the bar's menus are `Chrome`'s): whatever
//! opens takes them, unless something in it already did (Spotlight's
//! field); one giving way to the next hands them on; the last to close
//! gives them back to what had them before the first opened, unless they
//! left a menu by the keys and closed it. The handoff follows `Overlays`
//! (`moved`); the keys enter what opened after the draw that shows it
//! (`entered`), when its first control is in the frame `focus_next` walks.
//! Also the scrim and card every dialog on it is dressed in (`scrim`).

use super::super::entities::{
    Account, Derived, DialogStates, Entities, Net, Notifications, Observed, Overlay, OverlayDrawn,
    Overlays, Prefs, Reads, Session, SettingsPage, Slice, Spotlight, SpotlightMode, SpotlightView,
    Stands, Teardown, WindowEntities,
};
use super::super::{WindowKey, theme};
use super::fields::NativeInput;
use super::{BAR, Inset, chrome_inset, sidebar_width_of, view_inset};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::TextSize;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, div,
};
use std::collections::HashMap;

mod approve;
mod consent;
mod link_card;
mod open_at_login;
mod settings;
mod spotlight;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use settings::Kept;

struct Shown;

/// The list Enter waits for is drawn.
struct Listed;

pub(in crate::shell) struct OverlayLayer {
    app: Entities,
    key: WindowKey,
    drawn: Observed<Derived<OverlayDrawn>>,
    overlays: Entity<Overlays>,
    stands: Stands,
    spotlight: Entity<Spotlight>,
    spotlight_view: Entity<SpotlightView>,
    notifications: Entity<Notifications>,
    session: Entity<Session>,
    account: Entity<Account>,
    prefs: Entity<Slice<Prefs>>,
    teardown: Entity<Teardown>,
    kind: crate::shell::WindowKind,
    field: Entity<InputState>,
    approve_code: NativeInput,
    view_memory: NativeInput,
    view_memory_refused: Option<Phrase>,
    spotlight_rows: gpui_kit::ScrollHandle,
    enters: Option<spotlight::Enter>,
    list_waits: bool,
    listening: Option<settings::Listening>,
    listens: FocusHandle,
    asks_all_back: bool,
    agent_rows: gpui_kit::ScrollHandle,
    spotlight_fit: std::rc::Rc<std::cell::Cell<Option<gpui_kit::Pixels>>>,
    settings_rows: settings::Page,
    settings_moved: settings::Moved,
    checking: Option<settings::Checking>,
    text_size: NativeInput,
    text_size_refused: Option<Phrase>,
    text_size_hovered: Entity<Slice<bool>>,
    net: Net,
    stops: HashMap<gpui_kit::SharedString, FocusHandle>,
    covered: Option<Overlay>,
    pub(in crate::shell) refocus: Option<FocusHandle>,
    entering: Option<FocusHandle>,
    pub(in crate::shell) modal: FocusHandle,
    menu: FocusHandle,
    link_seat: Option<Entity<crate::runtime::Seat>>,
    card: FocusHandle,
    alone: bool,
    field_mode: SpotlightMode,
    field_asks: Option<(u64, usize)>,
    _notices: Option<Subscription>,
    _subscriptions: [Subscription; 9],
}

const SEARCH_PLACEHOLDER: Phrase = crate::sentences::search_programs_networks_actions;
const ASK_PLACEHOLDER: Phrase = crate::sentences::ask_agent;

impl EventEmitter<Shown> for OverlayLayer {}
impl EventEmitter<Listed> for OverlayLayer {}

impl OverlayLayer {
    pub(in crate::shell) fn new(
        app: Entities,
        key: WindowKey,
        own: &WindowEntities,
        menu: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let spotlight = app.windows.read(cx).spotlight().clone();
        let spotlight_view = app.windows.read(cx).spotlight_view().clone();
        let (notifications, session, account, prefs) = (
            app.notifications.clone(),
            app.session.clone(),
            app.account.clone(),
            app.prefs.clone(),
        );
        let t = Tongue::of(cx);
        let field =
            cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH_PLACEHOLDER.said(t)));
        let approve_code = NativeInput::new(
            Words::as_is("XXXX-XXXX"),
            false,
            |this: &mut Self, _, cx| {
                this.account
                    .update(cx, |account, cx| account.clear_error(cx));
            },
            |this: &mut Self, cx| {
                let code = this.approve_code.state.read(cx).value().to_string();
                this.account
                    .update(cx, |account, cx| account.approve_find(code, cx));
            },
            window,
            cx,
        );
        let view_memory = NativeInput::new(
            say!(t, device_most),
            false,
            |this: &mut Self, _, _| this.view_memory_refused = None,
            |this: &mut Self, cx| this.set_view_memory(cx),
            window,
            cx,
        )
        .on_leave(Self::set_view_memory, cx);
        let kept = prefs.clone();
        let held_view_memory = move |reads: &Reads| {
            let chosen = reads.read(&kept).get().view_bytes;
            let held = chosen.map(ducktape_host::session::view_mib);
            held.unwrap_or_default()
        };
        let view_memory = view_memory.shows(held_view_memory, window, cx);
        let text_size = NativeInput::new(
            Words::default(),
            false,
            |this: &mut Self, _, _| this.text_size_refused = None,
            |this: &mut Self, cx| this.set_text_size_typed(cx),
            window,
            cx,
        )
        .numeric()
        .on_leave(Self::set_text_size_typed, cx);
        let drawn_text_size = prefs.read(cx).get().drawn_text_size();
        text_size.set(drawn_text_size.points().to_string(), window, cx);
        let subscriptions = [
            cx.observe_in(&own.overlays, window, |this, _, window, cx| {
                this.moved(window, cx)
            }),
            cx.subscribe_in(
                &field,
                window,
                |this, field, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit(cx),
                    InputEvent::Change => {
                        this.enters = None;
                        let query = field.read(cx).value().to_string();
                        this.spotlight
                            .update(cx, |spotlight, cx| spotlight.set_query(query, cx));
                        if this.list_waits {
                            this.list_moved(window, cx);
                        }
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(&cx.entity(), window, |this, _, _: &Shown, window, cx| {
                this.entered(window, cx)
            }),
            cx.observe_in(&spotlight, window, |this, _, window, cx| {
                this.mode_shown(window, cx)
            }),
            cx.observe_in(&own.overlay, window, |this, _, window, cx| {
                this.card_keys_follow(cx);
                this.list_moved(window, cx)
            }),
            cx.observe(&spotlight_view, |this, _, cx| this.laid_out(cx)),
            cx.subscribe(&cx.entity(), |this, _, _: &Listed, cx| {
                this.run_what_is_picked(cx)
            }),
            cx.observe_window_bounds(window, |this, window, cx| this.list_moved(window, cx)),
            cx.observe_global_in::<TextSize>(window, Self::show_text_size),
        ];
        cx.defer_in(window, |this, window, cx| {
            this.moved(window, cx);
            this.mode_shown(window, cx);
            this.list_moved(window, cx);
        });
        Self {
            drawn: Observed::new(&own.overlay, cx),
            overlays: own.overlays.clone(),
            stands: own.stands.clone(),
            spotlight,
            spotlight_view,
            notifications,
            session,
            account,
            prefs,
            teardown: own.net.teardown.clone(),
            kind: own.kind,
            app,
            key,
            field,
            approve_code,
            view_memory,
            view_memory_refused: None,
            spotlight_rows: Default::default(),
            enters: None,
            list_waits: false,
            listening: None,
            listens: cx.focus_handle(),
            asks_all_back: false,
            agent_rows: Default::default(),
            spotlight_fit: Default::default(),
            settings_rows: Default::default(),
            settings_moved: Default::default(),
            checking: None,
            text_size,
            text_size_refused: None,
            text_size_hovered: own.text_size_hovered.clone(),
            net: own.net.clone(),
            stops: HashMap::new(),
            covered: None,
            refocus: None,
            entering: None,
            modal: cx.focus_handle(),
            menu,
            link_seat: None,
            card: cx.focus_handle(),
            alone: false,
            field_mode: SpotlightMode::Search,
            field_asks: None,
            _notices: None,
            _subscriptions: subscriptions,
        }
    }

    /// What holds the keys of the dialog that is open.
    pub(super) fn modal(&self) -> &FocusHandle {
        &self.modal
    }

    fn inset(&self, window: &Window, cx: &gpui_kit::App) -> Inset {
        let alone = self.alone | matches!(self.kind, crate::shell::WindowKind::Dialog(_));
        if alone {
            return Inset {
                top: 0.,
                left: 0.,
                menus: 0.,
                alone: true,
            };
        }
        if matches!(self.kind, crate::shell::WindowKind::View(_)) {
            return view_inset();
        }
        let framing = self.drawn.read(cx).get().framing.as_ref();
        match framing.filter(|framing| framing.on_desk) {
            Some(framing) => chrome_inset(
                framing.layout,
                sidebar_width_of(framing.sidebar_width, window),
            ),
            None => Inset {
                top: theme::traffic_lights(window).map_or(0., |_| BAR),
                left: 0.,
                menus: 0.,
                alone: false,
            },
        }
    }

    fn over_a_covered_question(&self, inset: Inset) -> gpui_kit::Stateful<gpui_kit::Div> {
        use gpui_kit::*;
        let key = self.key;
        let [windows, seen] = std::array::from_fn(|_| self.app.windows.clone());
        div()
            .id("covered-question")
            .debug_selector(|| "covered-question".to_owned())
            .absolute()
            .top(px(inset.top))
            .left(px(inset.left))
            .right_0()
            .bottom_0()
            .block_mouse_except_scroll()
            .on_hover(move |_, window, cx| {
                seen.update(cx, |windows, cx| {
                    windows.looks_whether_in_sight(key, window, cx)
                })
            })
            .on_any_mouse_down(move |_, _, cx| {
                windows.update(cx, |windows, cx| windows.bring_in_sight(key, cx))
            })
    }

    fn room(&self, window: &Window) -> (f32, f32) {
        let size = window.viewport_size();
        let high = f32::from(size.height) - self.stands.tall();
        (size.width.into(), high)
    }

    pub(in crate::shell) fn alone(mut self) -> Self {
        self.alone = true;
        self
    }

    #[cfg(test)]
    pub(in crate::shell) fn field_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        gpui_kit::Focusable::focus_handle(self.field.read(cx), cx).is_focused(window)
    }

    fn stop(&mut self, id: &str, cx: &gpui_kit::App) -> FocusHandle {
        self.stops
            .entry(id.to_owned().into())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text_size_hovered
            .update(cx, |hovered, cx| hovered.set(false, cx));
        let open = *self.overlays.read(cx).get();
        let says_notices = open == Some(Overlay::Settings(SettingsPage::Notifications));
        let registrar = push::Registered::of(cx).filter(|_| says_notices);
        self._notices = registrar.map(|it| cx.observe(&it, |_, _, cx| cx.notify()));
        let was = std::mem::replace(&mut self.covered, open);
        if was != open {
            self.listening = None;
            self.asks_all_back = false;
        }
        if kind(was) == kind(open) {
            return;
        }
        match (was, open) {
            (None, Some(_)) => self.refocus = window.focused(cx),
            (Some(_), None) => {
                let left = self
                    .overlays
                    .update(cx, |overlays, _| overlays.take_left_by_keys());
                self.entering = None;
                if let Some(back) = self.refocus.take().filter(|_| !left) {
                    back.focus(window, cx);
                }
            }
            _ => {}
        }
        let Some(open) = open else {
            return;
        };
        if open == Overlay::Approve {
            self.approve_code.wipe(window, cx);
            let code = self.approve_code.state.clone();
            code.update(cx, |code, cx| code.focus(window, cx));
        }
        if open == Overlay::Spotlight {
            let query = self.spotlight.read(cx).get().query.clone();
            self.field.update(cx, |field, cx| {
                field.set_value(query, window, cx);
                field.focus(window, cx);
            });
        }
        self.entering = Some(match open {
            Overlay::Network | Overlay::Menu(_) => self.menu.clone(),
            Overlay::Consent(_) => self.card.clone(),
            _ => self.modal.clone(),
        });
    }

    fn entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(into) = self.entering.take() else {
            return;
        };
        let is_a_question = into == self.card;
        if is_a_question | !into.contains_focused(window, cx) {
            into.focus(window, cx);
            if !is_a_question {
                window.focus_next(cx);
                if !into.contains_focused(window, cx) {
                    into.focus(window, cx);
                }
            }
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let state = self.spotlight.read(cx).get().clone();
        match state.mode {
            SpotlightMode::Search if state.filling.is_none() => self.enter(false, cx),
            SpotlightMode::Search => {
                let picked = (self.spotlight).update(cx, |spotlight, cx| spotlight.filled(cx));
                super::super::entities::actions::picked(
                    &self.overlays,
                    &self.app,
                    self.key,
                    picked,
                    cx,
                );
            }
            SpotlightMode::Ask => self.submit_ask(&state, cx),
        }
    }

    fn mode_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.spotlight.read(cx).get();
        let list = state.list_for();
        self.enters.take_if(|enter| !enter.waits_for(&list));
        let mode = state.mode;
        let filling = state.filling();
        let asks = filling.map(|act| (act.key, act.values.len()));
        let asked = filling
            .and_then(|act| act.asked())
            .map(|(name, _)| name.clone());
        let unmoved = (self.field_mode, self.field_asks) == (mode, asks);
        if unmoved {
            return;
        }
        let asks_moved = self.field_asks != asks;
        self.field_mode = mode;
        self.field_asks = asks;
        let said = match mode {
            SpotlightMode::Search => SEARCH_PLACEHOLDER,
            SpotlightMode::Ask => ASK_PLACEHOLDER,
        };
        let placeholder = match asked {
            Some(name) => Words::as_is(name),
            None => said.said(Tongue::of(cx)),
        };
        self.field.update(cx, |field, cx| {
            if asks_moved {
                field.set_value("", window, cx);
            }
            field.set_placeholder(placeholder, window, cx)
        });
    }

    fn dark(&self, cx: &gpui_kit::App) -> bool {
        let framing = self.drawn.read(cx).get().framing.as_ref();
        framing.is_some_and(|framing| framing.dark)
    }

    fn states(&self, cx: &gpui_kit::App) -> Option<DialogStates> {
        self.drawn.read(cx).get().states.clone()
    }

    /// The rows of the list as it is drawn.
    #[cfg(test)]
    pub(in crate::shell) fn rows(
        &self,
        cx: &gpui_kit::App,
    ) -> Vec<super::super::entities::SpotRow> {
        let Some(laid) = self.spotlight_view.read(cx).laid() else {
            return Vec::new();
        };
        let rows = laid.order.iter().filter_map(|row| laid.row(*row));
        rows.cloned().collect()
    }
}

fn kind(open: Option<Overlay>) -> Option<Overlay> {
    open.map(|open| match open {
        Overlay::Settings(_) => Overlay::Settings(Default::default()),
        open => open,
    })
}

impl Render for OverlayLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.overlays", 1);
        if self.entering.is_some() {
            cx.emit(Shown);
        }
        if self.lists_what_enter_waits_for(cx) {
            cx.emit(Listed);
        }
        let login_ask = self.drawn.read(cx).get().login_ask;
        let open = self.drawn.read(cx).get().open;
        if open != Some(Overlay::Settings(SettingsPage::Check)) {
            self.checking = None;
        }
        let dialog = match open {
            Some(Overlay::Spotlight) => Some(self.spotlight(window, cx)),
            Some(Overlay::Settings(page)) => Some(self.settings(page, window, cx)),
            Some(Overlay::Approve) => Some(self.approve(window, cx)),
            Some(Overlay::Card(id)) => Some(self.link_card(id, window, cx)),
            Some(Overlay::Consent(ask)) => Some(self.consent(ask, window, cx)),
            None if login_ask => Some(self.open_at_login(cx)),
            _ => None,
        };
        let may_be_covered = self.drawn.read(cx).get().question_may_be_covered;
        let shield = may_be_covered.then(|| self.over_a_covered_question(self.inset(window, cx)));
        let layer = div()
            .absolute()
            .inset_0()
            .size_full()
            .children(dialog)
            .children(shield);
        match self.drawn.read(cx).get().open {
            Some(Overlay::Settings(_)) => self.hears_the_text_keys(layer, cx),
            _ => layer,
        }
    }
}

const DIALOG_EDGE: f32 = 12.;
const CARD_EDGE: f32 = 1.;

pub(in crate::shell) fn card_edge(closes: Overlay, alone: bool) -> f32 {
    match !alone || (closes == Overlay::Spotlight && !cfg!(target_os = "macos")) {
        true => CARD_EDGE,
        false => 0.,
    }
}

pub(in crate::shell) fn dialog_size(overlay: Overlay) -> (f32, f32) {
    match overlay {
        Overlay::Spotlight => crate::shell::windows::SPOTLIGHT_SIZE,
        Overlay::Settings(_) => settings::SIZE,
        Overlay::Approve => approve::SIZE,
        Overlay::Consent(_) => consent::SIZE,
        Overlay::Card(_) => (
            link_card::SIZE.0.max(consent::SIZE.0),
            link_card::SIZE.1.max(consent::SIZE.1),
        ),
        Overlay::Network | Overlay::Menu(_) => super::chrome::MENU_SIZE,
    }
}

pub(in crate::shell) fn dialog_fit(high: f32, inset: Inset, tall: f32, top: f32) -> (f32, f32) {
    let room = high - inset.top;
    let top = (room - tall - DIALOG_EDGE).clamp(DIALOG_EDGE, top);
    (top, (room - top - DIALOG_EDGE).max(0.))
}

#[allow(clippy::too_many_arguments, reason = "one scrim, every dialog")]
pub(in crate::shell) fn scrim(
    id: impl Into<gpui_kit::SharedString>,
    role: gpui_kit::Role,
    name: Words,
    closes: Overlay,
    overlays: &Entity<Overlays>,
    modal: &FocusHandle,
    inset: Inset,
    ink: &super::super::ink::Ink,
    dress: impl FnOnce(gpui_kit::Stateful<gpui_kit::Div>) -> gpui_kit::AnyElement,
) -> gpui_kit::AnyElement {
    use crate::a11y::Control as _;
    use gpui_kit::component::FocusTrapElement as _;
    use gpui_kit::prelude::FluentBuilder as _;
    use gpui_kit::*;
    let id = id.into();
    let backdrop_id = SharedString::from(format!("{id}-backdrop"));
    let filled = inset.alone;
    let edge = card_edge(closes, filled);
    let overlays = overlays.clone();
    let backdrop = div()
        .id(backdrop_id.clone())
        .absolute()
        .top(px(inset.top))
        .left(px(inset.left))
        .right_0()
        .bottom_0()
        .occlude()
        .bg(ink.bg.opacity(0.6))
        .flex()
        .justify_center()
        .when(!filled, |backdrop| backdrop.px(px(DIALOG_EDGE)))
        .on_click(move |_, _, cx| {
            overlays.update(cx, |overlays, cx| overlays.close(closes, cx));
        });
    let selector = id.to_string();
    let card = div()
        .id(id)
        .debug_selector(move || selector)
        .control(role, name)
        .occlude()
        .flex()
        .flex_col()
        .bg(ink.bg)
        .text_color(ink.ink)
        .when(edge > 0., |card| {
            card.border(px(edge)).border_color(ink.line).shadow_lg()
        });
    backdrop
        .child(dress(crate::a11y::modal(card)))
        .focus_trap(backdrop_id, modal)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_rises_then_shrinks_to_stay_inside_a_short_window() {
        use crate::shell::layouts::DrawnLayout;
        let bar = chrome_inset(DrawnLayout::Bar, crate::shell::layers::SIDEBAR);
        assert_eq!(dialog_fit(800., bar, 680., 74.), (72., 680.));
        assert_eq!(dialog_fit(1000., bar, 680., 74.), (74., 878.));
        let (top, tall) = dialog_fit(480., bar, 680., 74.);
        assert_eq!(top, 12.);
        assert_eq!(bar.top + top + tall + 12., 480.);
        let side = chrome_inset(DrawnLayout::Sidebar, crate::shell::layers::SIDEBAR);
        assert_eq!(dialog_fit(800., side, 680., 74.), (74., 714.));
        let (top, tall) = dialog_fit(480., side, 680., 74.);
        assert_eq!(top + tall + 12., 480.);
    }
}
