//! The app's own keys, a mouse's side buttons among them: gpui actions, bound under key contexts the
//! windows set, and the same actions in the macOS menu bar. Which key does what is the table's
//! (`shortcuts`), a person's own choices in it: as one changes, every key is bound again (`follow`)
//! and the menu bar made again (`Windows`).
//!
//! What decides where a key goes is the key context of the focused element
//! and its parents: a window's root says what it is (`Ducktape`, `console`),
//! whether its network is past the launcher (`on_desk`, in every window: ⌘K
//! works there even with something open), whether the desk's keys reach it
//! (`desk`: the console on the desk, nothing open over it), and whether something is open over it
//! (`overlay`). A bound key runs its action and reaches no key listener, so what wants Tab, which
//! the kit's window root binds, or Escape answers an action in its own part of the window: a menu
//! says `menu`, and Spotlight says `asks` while Tab switches it between Search and Ask.
//!
//! The nearest context wins, so a text field's own keys would take the same ones from the app, and which
//! those are differs by platform: every shortcut is bound again in a field that stands where it is heard.
//!
//! A view's text field takes its claimed keys, and a focused
//! view node the keys it consumes, at the keystroke interceptor, before any binding. An empty window's ↑↓ and Enter are its field's
//! (`layers::EmptyPane` takes them), and Tab there moves focus. A desk window is a
//! pane; an OS window's root is a `WindowRoot`.

use super::entities::{Overlay, Popover, Prefs, Slice};
use super::shortcuts::{Does, Held, Toward};
use super::*;
use crate::ui::layout::{Content, Side};
use ducktape_host::session::TextSize;
use ducktape_host::shortcuts::{Chosen, written};
use gpui_kit::{
    Action, App, Context, Entity, KeyBinding, KeyBindingContextPredicate, KeyContext, KeyDownEvent,
    Menu, MenuItem,
};
use std::rc::Rc;
use view_wire::gpui::Keystroke;

pub(crate) fn os() -> gpui_kit::OperatingSystem {
    match mac() {
        true => gpui_kit::OperatingSystem::Mac,
        false => gpui_kit::OperatingSystem::Linux,
    }
}

pub(crate) fn mac() -> bool {
    ducktape_host::contract::os().facts().mac_modifiers
}

pub(crate) fn mac_labels() -> bool {
    mac() || on_a_mac_page()
}

#[cfg(target_arch = "wasm32")]
fn on_a_mac_page() -> bool {
    web_sys::window()
        .and_then(|page| page.navigator().platform().ok())
        .is_some_and(|platform| platform.starts_with("Mac"))
}

#[cfg(not(target_arch = "wasm32"))]
fn on_a_mac_page() -> bool {
    false
}

gpui_kit::actions!(
    desk,
    [
        Quit,
        NewWindow,
        CloseWindow,
        CycleForward,
        CycleBack,
        NextTab,
        PreviousTab,
        GoBack,
        GoForward,
        PaneAlone,
        KeepOnTop,
        ToggleSpotlight,
        AskSpotlight,
        OpenSettings,
        OpenHelp,
        CloseOverlay,
        MenuTab,
        MenuTabBack,
        SwitchMode,
        TextLarger,
        TextSmaller,
        TextReset,
    ]
);

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = desk, no_json)]
pub(crate) struct FocusPane(pub(crate) usize);

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = desk, no_json)]
pub(crate) struct SwitchNetwork(pub(crate) usize);

/// The keys to the place so many after the first, whatever tabs the one with them has.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = desk, no_json)]
pub(crate) struct FocusPlace(pub(crate) usize);

/// The keys to the pane on that side.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = desk, no_json)]
pub(crate) struct GoToSide(pub(crate) Side);

/// The pane with the keys one step to that side.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = desk, no_json)]
pub(crate) struct CarryToSide(pub(crate) Side);

/// The line of the pane with the keys moved to that side.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = desk, no_json)]
pub(crate) struct SizeToSide(pub(crate) Side);

pub(super) const CONTEXT: &str = "Ducktape";

pub(super) const MENU: &str = "menu";

pub(super) const ASKS: &str = "asks";

/// Where a shortcut is heard, and a text field that stands there.
type Heard = &'static [Option<&'static str>];

const DESK: Heard = &[Some("Ducktape && desk"), Some("Ducktape && desk > Input")];

const UNCOVERED: Heard = &[
    Some("Ducktape && on_desk && !overlay"),
    Some("Ducktape && on_desk && !overlay > Input"),
];

const PAST_THE_LAUNCHER: Heard = &[
    Some("Ducktape && on_desk"),
    Some("Ducktape && on_desk > Input"),
];

const EVERY_WINDOW: Heard = &[Some(CONTEXT), Some("Ducktape > Input")];

const EVERYWHERE: Heard = &[None];

/// Where `does` is heard and what it runs there, one action for each number where it counts. The
/// launcher's key is the system's to hold (`tray`), and a network is moved by its own tile.
fn answers(does: Does) -> (Heard, Vec<Box<dyn Action>>) {
    fn one(heard: Heard, action: impl Action) -> (Heard, Vec<Box<dyn Action>>) {
        (heard, vec![Box::new(action)])
    }
    fn counted<A: Action>(heard: Heard, nth: fn(usize) -> A) -> (Heard, Vec<Box<dyn Action>>) {
        let actions = (0..9).map(|at| -> Box<dyn Action> { Box::new(nth(at)) });
        (heard, actions.collect())
    }
    match does {
        Does::NewWindow => one(DESK, NewWindow),
        Does::CloseWindow => one(EVERY_WINDOW, CloseWindow),
        Does::Alone => one(DESK, PaneAlone),
        Does::KeepOnTop => one(EVERY_WINDOW, KeepOnTop),
        Does::Back => one(UNCOVERED, GoBack),
        Does::Forward => one(UNCOVERED, GoForward),
        Does::NextTab => one(DESK, NextTab),
        Does::PreviousTab => one(DESK, PreviousTab),
        Does::TabByNumber => counted(DESK, FocusPane),
        Does::NextWindow => one(DESK, CycleForward),
        Does::PreviousWindow => one(DESK, CycleBack),
        Does::WindowByNumber => counted(DESK, FocusPlace),
        Does::To(Toward::Go, side) => one(DESK, GoToSide(side)),
        Does::To(Toward::Carry, side) => one(DESK, CarryToSide(side)),
        Does::To(Toward::Size, side) => one(DESK, SizeToSide(side)),
        Does::Search => one(PAST_THE_LAUNCHER, ToggleSpotlight),
        Does::Ask => one(PAST_THE_LAUNCHER, AskSpotlight),
        Does::NetworkByNumber => counted(PAST_THE_LAUNCHER, SwitchNetwork),
        Does::TextLarger => one(EVERYWHERE, TextLarger),
        Does::TextSmaller => one(EVERYWHERE, TextSmaller),
        Does::TextReset => one(EVERYWHERE, TextReset),
        Does::Settings => one(EVERY_WINDOW, OpenSettings),
        Does::Help => one(DESK, OpenHelp),
        Does::Quit => one(EVERYWHERE, Quit),
        Does::Launcher | Does::NetworkUp | Does::NetworkDown => (&[], Vec::new()),
    }
}

fn shortcut_bindings(held: &Held, cx: &App) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for (does, key) in held.every_key() {
        let (heard, actions) = answers(does);
        for (nth, action) in actions.iter().enumerate() {
            let press = Keystroke {
                modifiers: key.modifiers,
                key: match does.counts() {
                    true => (nth + 1).to_string(),
                    false => key.key.clone(),
                },
                key_char: None,
            };
            let press = written(&press, mac());
            bindings.extend(heard.iter().filter_map(|within| {
                let within = within.map(KeyBindingContextPredicate::parse).transpose();
                let within = within.ok()?.map(Rc::new);
                KeyBinding::load(&press, action.boxed_clone(), within, false, None, cx).ok()
            }));
        }
    }
    bindings
}

/// The keys no shortcut can take.
fn fixed_bindings() -> Vec<KeyBinding> {
    let sides = UNCOVERED.iter().flat_map(|within| {
        [
            KeyBinding::new("mouseback", GoBack, *within),
            KeyBinding::new("mouseforward", GoForward, *within),
        ]
    });
    let own = [
        KeyBinding::new("escape", CloseOverlay, Some("Ducktape && overlay")),
        KeyBinding::new("tab", MenuTab, Some(MENU)),
        KeyBinding::new("shift-tab", MenuTabBack, Some(MENU)),
        KeyBinding::new("tab", SwitchMode, Some(ASKS)),
    ];
    own.into_iter().chain(sides).collect()
}

/// The keys as the person has them, from now on.
pub(crate) fn follow(prefs: &Entity<Slice<Prefs>>, cx: &mut App) {
    hear(prefs, cx);
    cx.observe(prefs, |prefs, cx| hear(&prefs, cx)).detach();
}

fn hear(prefs: &Entity<Slice<Prefs>>, cx: &mut App) {
    let held = Held::of(prefs.read(cx).get(), super::windows::can_keep_above(cx));
    if cx.try_global::<Held>() != Some(&held) {
        bind(held, cx);
    }
    let chosen = super::shortcuts::chosen_for_views(prefs.read(cx).get());
    if cx.try_global::<Chosen>() != Some(&chosen) {
        cx.set_global(chosen);
    }
}

/// `held` in place of every key of ours, after the kit's own, so ours win where both are heard.
pub(crate) fn bind(held: Held, cx: &mut App) {
    let keymap = cx.key_bindings();
    let is_the_kits = |binding: &&KeyBinding| !binding.action().name().starts_with("desk::");
    let kits: Vec<KeyBinding> = (keymap.borrow().bindings())
        .filter(is_the_kits)
        .cloned()
        .collect();
    let ours = shortcut_bindings(&held, cx);
    cx.clear_key_bindings();
    cx.bind_keys(kits);
    cx.bind_keys(ours);
    cx.bind_keys(fixed_bindings());
    cx.set_global(held);
}

pub(crate) fn menus(on_top: bool, cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    cx.set_menus(menu_bar(on_top, ducktape_host::locale::Tongue::of(cx)));
}

fn menu_bar(on_top: bool, t: ducktape_host::locale::Tongue) -> Vec<Menu> {
    let go = Menu::new(say!(t, go_to_window)).items([
        MenuItem::action(say!(t, on_left), GoToSide(Side::Left)),
        MenuItem::action(say!(t, on_right), GoToSide(Side::Right)),
        MenuItem::action(say!(t, above), GoToSide(Side::Top)),
        MenuItem::action(say!(t, below), GoToSide(Side::Bottom)),
    ]);
    let carry = Menu::new(say!(t, move_this_window)).items([
        MenuItem::action(say!(t, left), CarryToSide(Side::Left)),
        MenuItem::action(say!(t, right), CarryToSide(Side::Right)),
        MenuItem::action(say!(t, up), CarryToSide(Side::Top)),
        MenuItem::action(say!(t, down), CarryToSide(Side::Bottom)),
    ]);
    let size = Menu::new(say!(t, move_line_beside_it)).items([
        MenuItem::action(say!(t, left), SizeToSide(Side::Left)),
        MenuItem::action(say!(t, right), SizeToSide(Side::Right)),
        MenuItem::action(say!(t, up), SizeToSide(Side::Top)),
        MenuItem::action(say!(t, down), SizeToSide(Side::Bottom)),
    ]);
    vec![
        Menu::new("Ducktape").items([
            MenuItem::action(say!(t, settings_dots), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(say!(t, quit_ducktape), Quit),
        ]),
        Menu::new(say!(t, view)).items([
            MenuItem::action(say!(t, search), ToggleSpotlight),
            MenuItem::action(say!(t, ask_agent_in_menu), AskSpotlight),
            MenuItem::separator(),
            MenuItem::action(say!(t, larger_text_in_menu), TextLarger),
            MenuItem::action(say!(t, smaller_text_in_menu), TextSmaller),
            MenuItem::action(say!(t, default_text_size), TextReset),
        ]),
        Menu::new(say!(t, window)).windows().items([
            MenuItem::action(say!(t, new_tab_in_menu), NewWindow),
            MenuItem::action(say!(t, close), CloseWindow),
            MenuItem::separator(),
            MenuItem::action(say!(t, show_only_this_window_in_menu), PaneAlone),
            MenuItem::submenu(go),
            MenuItem::submenu(carry),
            MenuItem::submenu(size),
            MenuItem::action(say!(t, keep_on_top_in_menu), KeepOnTop).checked(on_top),
            MenuItem::separator(),
            MenuItem::action(say!(t, next_tab_in_menu), NextTab),
            MenuItem::action(say!(t, previous_tab_in_menu), PreviousTab),
            MenuItem::action(say!(t, next_window_in_menu), CycleForward),
            MenuItem::action(say!(t, previous_window_in_menu), CycleBack),
        ]),
        Menu::new(say!(t, help)).items([MenuItem::action(say!(t, ducktape_help), OpenHelp)]),
    ]
}

impl WindowRoot {
    fn text_size(&self, step: fn(TextSize) -> Option<TextSize>, cx: &mut Context<Self>) {
        let overlaid = self.overlays.read(cx).get().is_some();
        if overlaid {
            return;
        }
        let layout = self.desk.read(cx).get();
        let Some(pane) = layout.front_pane().filter(|pane| pane.is_view()) else {
            return;
        };
        let every_window = self.app.prefs.read(cx).get().drawn_text_size();
        let (instance, now) = (pane.instance, pane.text_size.unwrap_or(every_window));
        let size = step(now);
        self.desk
            .update(cx, |desk, cx| desk.set_text_size(instance, size, cx));
        let points = size.unwrap_or(every_window).points();
        let t = ducktape_host::locale::Tongue::of(cx);
        let said = say!(t, text_size_points, points);
        super::spoken::say(said, cx);
    }

    pub(super) fn key_context(&self, cx: &gpui_kit::App) -> KeyContext {
        let drawn = self.drawn.read(cx).get();
        let mut context = context_of(self.kind, self.on_desk(cx), drawn.overlaid);
        let dialog_over_a_view = drawn.dialog && matches!(self.kind, WindowKind::View(_));
        if dialog_over_a_view {
            context.add("overlay");
        }
        context
    }

    fn another_window(&self, window: &gpui_kit::Window, cx: &mut Context<Self>) {
        let desk = self.desk.read(cx).get();
        let content = (desk.front_pane())
            .filter(|pane| !pane.is_empty())
            .map(|pane| pane.content);
        let (bounds, zoom) = (window.bounds(), window.zoom());
        let display = window.display(cx).map(|display| display.bounds());
        let (windows, key) = (self.app.windows.clone(), self.key);
        cx.defer(move |cx| {
            windows.update(cx, |windows, cx| {
                let Some(net) = windows.net_of(key) else {
                    return;
                };
                let program = content.and_then(Content::program);
                let extent = super::windows::popout_extent(&net.network, program);
                let extent = extent.map(|side| side * zoom);
                let at = super::windows::cascade(bounds, display, extent);
                match content {
                    Some(content) => windows.open_another(content, &net, Some(at), cx),
                    None => windows.show_spotlight(Some(key), cx),
                }
            })
        });
    }

    /// Closes what is open over this window, and says whether anything was.
    fn close_overlay(&self, cx: &mut Context<Self>) -> bool {
        self.overlays.update(cx, |overlays, cx| {
            let open = *overlays.get();
            if let Some(open) = open {
                overlays.close(open, cx);
            }
            open.is_some()
        })
    }

    /// `moves` on the desk; in the Headless layout, which has none, the keys go to the next OS window.
    fn cycle(
        &mut self,
        forward: bool,
        moves: PaneMessage,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.windows.read(cx).headless() {
            let (windows, key) = (self.app.windows.clone(), self.key);
            cx.defer(move |cx| windows.update(cx, |windows, cx| windows.cycle(key, forward, cx)));
        } else {
            self.pane_message(moves, window, cx);
        }
    }

    pub(super) fn on_keys(
        &self,
        root: gpui_kit::Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::prelude::FluentBuilder as _;
        let asks = self.drawn.read(cx).get().asks;
        root.key_context(self.key_context(cx))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let presses = ["enter", "space"].contains(&event.keystroke.key.as_str());
                let windows = this.app.windows.clone();
                let is_covered = windows.read(cx).another_may_cover(this.key, cx);
                if presses & is_covered {
                    cx.stop_propagation();
                    windows.update(cx, |windows, cx| windows.bring_in_sight(this.key, cx));
                }
            }))
            .on_action(|_: &gpui_kit::base::input::Copy, window, cx| {
                crate::render::pointer::copy(window, cx)
            })
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                let stands_over_the_tabs = this.kind == WindowKind::Console;
                if stands_over_the_tabs && this.close_overlay(cx) {
                    return;
                }
                match this.command_w_pane(cx) {
                    Some(index) => this.pane_message(PaneMessage::Close(index), window, cx),
                    None => this.close_by_key(window, cx),
                }
            }))
            .on_action(cx.listener(|this, _: &NewWindow, window, cx| {
                match this.app.windows.read(cx).headless() {
                    true => this.another_window(window, cx),
                    false => this.pane_message(PaneMessage::Another(Content::Empty), window, cx),
                }
            }))
            .on_action(cx.listener(|this, _: &PaneAlone, window, cx| this.pane_alone(window, cx)))
            .on_action(
                cx.listener(|this, FocusPlace(nth): &FocusPlace, window, cx| {
                    this.pane_by_key(PaneMessage::Place(*nth), window, cx)
                }),
            )
            .on_action(cx.listener(|this, GoToSide(side): &GoToSide, window, cx| {
                this.pane_by_key(PaneMessage::Go(*side), window, cx)
            }))
            .on_action(
                cx.listener(|this, CarryToSide(side): &CarryToSide, window, cx| {
                    this.pane_by_key(PaneMessage::Carry(*side), window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, SizeToSide(side): &SizeToSide, window, cx| {
                    this.pane_by_key(PaneMessage::Size(*side), window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &TextLarger, _, cx| {
                this.text_size(|size| Some(size.larger()), cx)
            }))
            .on_action(cx.listener(|this, _: &TextSmaller, _, cx| {
                this.text_size(|size| Some(size.smaller()), cx)
            }))
            .on_action(cx.listener(|this, _: &TextReset, _, cx| this.text_size(|_| None, cx)))
            .on_action(cx.listener(|this, _: &KeepOnTop, _, cx| {
                let key = this.key;
                this.app
                    .windows
                    .update(cx, |windows, cx| windows.toggle_on_top(key, cx));
            }))
            .on_action(cx.listener(|this, _: &CycleForward, window, cx| {
                this.cycle(true, PaneMessage::Cycle { forward: true }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CycleBack, window, cx| {
                this.cycle(false, PaneMessage::Cycle { forward: false }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.cycle(true, PaneMessage::Turn { forward: true }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.cycle(false, PaneMessage::Turn { forward: false }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| {
                this.pane_message(PaneMessage::Back, window, cx)
            }))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| {
                this.pane_message(PaneMessage::Forward, window, cx)
            }))
            .on_action(cx.listener(|this, FocusPane(nth): &FocusPane, window, cx| {
                this.pane_message(PaneMessage::Tab(*nth), window, cx)
            }))
            .on_action(
                cx.listener(|this, SwitchNetwork(place): &SwitchNetwork, _, cx| {
                    let (windows, key, place) = (this.app.windows.clone(), this.key, *place);
                    cx.defer(move |cx| {
                        windows.update(cx, |windows, cx| {
                            windows.switch_to_network_at(key, place, cx)
                        })
                    });
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleSpotlight, _, cx| {
                let (windows, key) = (this.app.windows.clone(), this.key);
                cx.defer(move |cx| {
                    windows.update(cx, |windows, cx| windows.toggle_spotlight(key, cx))
                });
            }))
            .when(asks, |root| {
                root.on_action(cx.listener(|this, _: &AskSpotlight, _, cx| {
                    let (windows, key) = (this.app.windows.clone(), this.key);
                    cx.defer(move |cx| {
                        windows.update(cx, |windows, cx| windows.asks(Some(key), cx))
                    });
                }))
            })
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                let windows = this.app.windows.clone();
                cx.defer(move |cx| {
                    windows.update(cx, |windows, cx| windows.open_settings(None, cx))
                });
            }))
            .on_action(cx.listener(|this, _: &OpenHelp, _, cx| {
                this.overlays.update(cx, |overlays, cx| {
                    overlays.close(Overlay::Menu(Popover::Node), cx)
                });
                this.app
                    .windows
                    .update(cx, |windows, cx| windows.help_asked(cx));
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, _, cx| _ = this.close_overlay(cx)))
    }
}

fn context_of(kind: WindowKind, on_desk: bool, open: bool) -> KeyContext {
    let mut context = KeyContext::new_with_defaults(os());
    context.add(CONTEXT);
    let overlay = open && matches!(kind, WindowKind::Console | WindowKind::Dialog(_));
    if kind == WindowKind::Console {
        context.add("console");
    }
    if on_desk {
        context.add("on_desk");
    }
    if overlay {
        context.add("overlay");
    }
    if kind == WindowKind::Console && on_desk && !overlay {
        context.add("desk");
    }
    context
}

#[cfg(test)]
mod tests {
    use super::*;

    gpui_kit::actions!(field, [Edits]);

    /// The keys as they come, bound.
    fn comes(cx: &mut App) {
        bind(as_they_come(), cx);
    }

    fn as_they_come() -> Held {
        Held::of(&Prefs::load(), true)
    }

    /// The first key `does` comes with, one that counts at the number `nth`.
    fn stroke(does: Does, nth: usize) -> String {
        let held = as_they_come();
        let key = held.keys(does).first().expect("a key");
        let key = Keystroke {
            key: match does.counts() {
                true => nth.to_string(),
                false => key.key.clone(),
            },
            ..key.clone()
        };
        written(&key, mac())
    }

    fn resolve(
        stroke: &str,
        contexts: &[&str],
        cx: &mut gpui_kit::TestAppContext,
    ) -> Option<String> {
        let stack = contexts
            .iter()
            .map(|context| KeyContext::parse(context).unwrap())
            .collect();
        resolve_in(stroke, stack, cx)
    }

    fn resolve_in(
        stroke: &str,
        stack: Vec<KeyContext>,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Option<String> {
        cx.update(|cx| {
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let keystroke = gpui_kit::Keystroke::parse_with_os(stroke, super::os()).unwrap();
            let (bindings, _) = keymap.bindings_for_input(&[keystroke], &stack);
            bindings
                .first()
                .map(|binding| binding.action().name().to_owned())
        })
    }

    #[gpui_kit::test]
    fn the_desks_keys_answer_only_where_their_context_says(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        let desk = "Ducktape console on_desk desk";
        for new_tab in ["secondary-t", "secondary-n"] {
            assert_eq!(
                resolve(new_tab, &[desk], cx).as_deref(),
                Some("desk::NewWindow")
            );
            assert_eq!(
                resolve(new_tab, &["Ducktape console"], cx),
                None,
                "the launcher"
            );
            assert_eq!(
                resolve(new_tab, &["Ducktape console on_desk overlay"], cx),
                None,
                "an overlay keeps its keys"
            );
        }
        assert_eq!(resolve("secondary-d", &[desk], cx), None);
        assert_eq!(resolve("secondary-shift-d", &[desk], cx), None);
        assert_eq!(
            resolve("secondary-w", &["Ducktape console on_desk overlay"], cx).as_deref(),
            Some("desk::CloseWindow")
        );
        assert_eq!(resolve("3", &[desk], cx), None, "a pane with a view types");
        assert_eq!(
            resolve("escape", &["Ducktape console on_desk overlay"], cx).as_deref(),
            Some("desk::CloseOverlay")
        );
        assert_eq!(resolve("escape", &[desk], cx), None);
    }

    #[gpui_kit::test]
    fn search_answers_in_every_window_past_the_launcher(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        let windows = [
            WindowKind::Console,
            WindowKind::View("chat".into()),
            WindowKind::Dialog(Overlay::Spotlight),
        ];
        for kind in windows {
            for open in [false, true] {
                assert_eq!(
                    resolve_in("secondary-k", vec![context_of(kind, true, open)], cx).as_deref(),
                    Some("desk::ToggleSpotlight"),
                    "{kind:?}, something open over it: {open}"
                );
            }
            assert_eq!(
                resolve_in("secondary-k", vec![context_of(kind, false, false)], cx),
                None,
                "{kind:?} on the launcher"
            );
        }
        let popped = context_of(WindowKind::View("chat".into()), true, false);
        assert_eq!(
            resolve_in("secondary-shift-enter", vec![popped], cx),
            None,
            "the desk's own keys stay the console's"
        );
    }

    #[gpui_kit::test]
    fn back_and_forward_answer_in_every_window_with_nothing_over_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(comes);
        let (back, forward) = (stroke(Does::Back, 1), stroke(Does::Forward, 1));
        for (stroke, action) in [
            (&*back, "desk::GoBack"),
            ("mouseback", "desk::GoBack"),
            (&*forward, "desk::GoForward"),
            ("mouseforward", "desk::GoForward"),
        ] {
            for kind in [WindowKind::Console, WindowKind::View("chat".into())] {
                let window = context_of(kind, true, false);
                let mut covered = window.clone();
                covered.add("overlay");
                assert_eq!(
                    resolve_in(stroke, vec![window], cx).as_deref(),
                    Some(action),
                    "{stroke} in {kind:?}"
                );
                for (stack, why) in [
                    (vec![context_of(kind, false, false)], "the launcher"),
                    (vec![covered], "what is over the window keeps its keys"),
                ] {
                    assert_eq!(resolve_in(stroke, stack, cx), None, "{stroke}: {why}");
                }
            }
        }
    }

    #[gpui_kit::test]
    fn escape_closes_the_overlay_its_window_shows(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        for kind in [WindowKind::Console, WindowKind::Dialog(Overlay::Spotlight)] {
            assert_eq!(
                resolve_in("escape", vec![context_of(kind, false, true)], cx).as_deref(),
                Some("desk::CloseOverlay"),
                "{kind:?}"
            );
            assert_eq!(
                resolve_in("escape", vec![context_of(kind, false, false)], cx),
                None,
                "{kind:?}"
            );
        }
        let view = WindowKind::View("chat".into());
        assert_eq!(
            resolve_in("escape", vec![context_of(view, false, true)], cx),
            None
        );
    }

    #[gpui_kit::test]
    fn settings_answers_on_every_screen(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        for context in [
            "Ducktape console",
            "Ducktape console on_desk desk",
            "Ducktape console on_desk overlay",
            "Ducktape",
        ] {
            assert_eq!(
                resolve("secondary-,", &[context], cx).as_deref(),
                Some("desk::OpenSettings"),
                "{context}"
            );
        }
    }

    #[gpui_kit::test]
    fn the_alone_chord_answers_on_the_desk_only(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        let desk = "Ducktape console on_desk desk";
        let stroke = "secondary-shift-enter";
        assert_eq!(
            resolve(stroke, &[desk], cx).as_deref(),
            Some("desk::PaneAlone")
        );
        assert_eq!(resolve(stroke, &["Ducktape console"], cx), None);
        assert_eq!(
            resolve(stroke, &["Ducktape console on_desk overlay"], cx),
            None,
            "an overlay keeps its keys"
        );
        for free in ["secondary-enter", "secondary-m", "secondary-shift-m"] {
            assert_eq!(resolve(free, &[desk], cx), None, "{free}");
        }
    }

    /// Every key that names a side of the desk or one of its places, and the action it is for.
    fn keys_about_the_desk() -> Vec<(String, &'static str)> {
        let sides = [
            (Toward::Go, "desk::GoToSide"),
            (Toward::Carry, "desk::CarryToSide"),
            (Toward::Size, "desk::SizeToSide"),
        ];
        let sides = sides.into_iter().flat_map(|(toward, action)| {
            Side::EVERY.map(|side| (stroke(Does::To(toward, side), 1), action))
        });
        let places = (1..=9).map(|nth| (stroke(Does::WindowByNumber, nth), "desk::FocusPlace"));
        sides.chain(places).collect()
    }

    #[gpui_kit::test]
    fn the_keys_about_the_desk_answer_on_it_only(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        let desk = "Ducktape console on_desk desk";
        for (stroke, action) in &keys_about_the_desk() {
            assert_eq!(
                resolve(stroke, &[desk], cx).as_deref(),
                Some(*action),
                "{stroke}"
            );
            assert_eq!(resolve(stroke, &["Ducktape console"], cx), None);
            assert_eq!(
                resolve(stroke, &["Ducktape console on_desk overlay"], cx),
                None,
                "an overlay keeps its keys"
            );
        }
        if !cfg!(target_os = "macos") {
            assert_eq!(
                resolve("ctrl-alt-enter", &[desk], cx).as_deref(),
                Some("desk::PaneAlone")
            );
        }
    }

    /// A text field has keys of its own, some on one platform alone, and stands nearer the focus than the
    /// desk does: here one has every key a shortcut has.
    #[gpui_kit::test]
    fn a_text_field_keeps_no_key_from_a_shortcut(cx: &mut gpui_kit::TestAppContext) {
        let held = as_they_come();
        let own = held.every_key().filter_map(|(does, key)| {
            let (heard, actions) = answers(does);
            let action = actions.first()?.name().to_owned();
            let is_the_desks = [DESK[0], UNCOVERED[0]].contains(&heard[0]);
            Some((&*written(key, mac()).leak(), action, is_the_desks))
        });
        let own: Vec<(&'static str, String, bool)> = own.collect();
        cx.update(|cx| {
            let taken = own.iter();
            let taken = taken.map(|&(stroke, ..)| KeyBinding::new(stroke, Edits, Some("Input")));
            cx.bind_keys(taken);
            comes(cx);
        });
        let field = ["Ducktape console on_desk desk", "pane", "Input"];
        let covered = ["Ducktape console on_desk overlay", "Input"];
        for (stroke, action, is_the_desks) in &own {
            assert_eq!(
                resolve(stroke, &field, cx).as_ref(),
                Some(action),
                "{stroke}"
            );
            let over_the_desk = match is_the_desks {
                true => "field::Edits",
                false => action,
            };
            assert_eq!(
                resolve(stroke, &covered, cx).as_deref(),
                Some(over_the_desk),
                "{stroke}"
            );
        }
    }

    #[gpui_kit::test]
    fn a_key_a_person_chose_is_heard_and_the_one_it_had_is_not(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;
        cx.update(comes);
        let (desk, before) = ("Ducktape console on_desk desk", stroke(Does::NewWindow, 1));
        let chosen = Keystroke::parse("f9").unwrap();
        let picks = as_they_come().pick(Does::NewWindow, Some(vec![chosen]));
        let _prefs = cx.update(|cx| {
            let prefs = cx.new(|_| Slice::new(Prefs::load()));
            follow(&prefs, cx);
            super::super::shortcuts::keep(picks, &prefs, cx);
            prefs
        });
        assert_eq!(resolve(&before, &[desk], cx), None, "the key it had");
        for stack in [&[desk][..], &[desk, "pane", "Input"]] {
            let heard = resolve("f9", stack, cx);
            assert_eq!(heard.as_deref(), Some("desk::NewWindow"), "{stack:?}");
        }
        assert_eq!(
            resolve("escape", &["Ducktape console on_desk overlay"], cx).as_deref(),
            Some("desk::CloseOverlay"),
            "what no shortcut can take stays"
        );
    }

    /// The kit binds its fields' keys once, and they are there after every change.
    #[gpui_kit::test]
    fn the_kits_own_keys_stay_as_shortcuts_change(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| cx.bind_keys([KeyBinding::new("f8", Edits, Some("Input"))]));
        let field = ["Ducktape console on_desk desk", "Input"];
        for _ in 0..2 {
            cx.update(comes);
            let heard = resolve("f8", &field, cx);
            assert_eq!(heard.as_deref(), Some("field::Edits"));
        }
        let bound = cx.update(|cx| cx.key_bindings().borrow().bindings().count());
        cx.update(comes);
        let again = cx.update(|cx| cx.key_bindings().borrow().bindings().count());
        assert_eq!(bound, again, "the old ones stayed beside the new");
    }

    /// A platform hands Shift and ` on as ~ with no Shift.
    #[gpui_kit::test]
    fn shift_goes_round_the_windows_the_other_way(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        let desk = "Ducktape console on_desk desk";
        let forward = stroke(Does::NextWindow, 1);
        let back = forward.replace('`', "~");
        for (stroke, action) in [(forward, "desk::CycleForward"), (back, "desk::CycleBack")] {
            assert_eq!(resolve(&stroke, &[desk], cx).as_deref(), Some(action));
        }
    }

    #[gpui_kit::test]
    fn no_desk_chord_takes_a_key_gnome_or_text_editing_owns(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        let desk = "Ducktape console on_desk desk";
        let mut owned = vec![
            "ctrl-alt-tab".to_owned(),
            "ctrl-alt-shift-tab".to_owned(),
            "ctrl-alt-escape".to_owned(),
            "ctrl-alt-shift-escape".to_owned(),
            "ctrl-alt-delete".to_owned(),
            "ctrl-alt-shift-r".to_owned(),
        ];
        for arrow in ["left", "right", "up", "down"] {
            for held in ["ctrl", "ctrl-shift", "ctrl-alt", "ctrl-alt-shift"] {
                owned.push(format!("{held}-{arrow}"));
            }
        }
        for nth in 1..=12 {
            owned.push(format!("ctrl-alt-f{nth}"));
        }
        for nth in 1..=9 {
            owned.push(format!("ctrl-super-{nth}"));
        }
        for stroke in &owned {
            assert_eq!(resolve(stroke, &[desk], cx), None, "{stroke}");
        }
    }

    #[gpui_kit::test]
    fn the_network_keys_answer_past_the_launcher_beside_the_pane_keys(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(comes);
        let desk = "Ducktape console on_desk desk";
        for nth in 1..=9 {
            let network = &stroke(Does::NetworkByNumber, nth);
            for context in [desk, "Ducktape console on_desk overlay", "Ducktape on_desk"] {
                assert_eq!(
                    resolve(network, &[context], cx).as_deref(),
                    Some("desk::SwitchNetwork"),
                    "{network} in {context}"
                );
            }
            assert_eq!(
                resolve(network, &["Ducktape console"], cx),
                None,
                "the launcher"
            );
            assert_eq!(
                resolve(&stroke(Does::TabByNumber, nth), &[desk], cx).as_deref(),
                Some("desk::FocusPane"),
                "{nth}"
            );
        }
    }

    #[gpui_kit::test]
    fn the_text_size_keys_answer_on_every_screen(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        for context in [
            "Ducktape console",
            "Ducktape console on_desk desk",
            "Ducktape console on_desk overlay",
            "Ducktape",
        ] {
            for (stroke, action) in [
                ("secondary-=", "desk::TextLarger"),
                ("secondary-+", "desk::TextLarger"),
                ("secondary--", "desk::TextSmaller"),
                ("secondary-0", "desk::TextReset"),
            ] {
                assert_eq!(
                    resolve(stroke, &[context], cx).as_deref(),
                    Some(action),
                    "{stroke} in {context}"
                );
            }
        }
    }

    #[gpui_kit::test]
    fn keep_on_top_answers_in_every_window(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        for context in [
            "Ducktape console on_desk desk",
            "Ducktape console on_desk overlay",
            "Ducktape",
        ] {
            assert_eq!(
                resolve("secondary-shift-t", &[context], cx).as_deref(),
                Some("desk::KeepOnTop"),
                "{context}"
            );
        }
    }

    #[test]
    fn the_window_menus_keep_on_top_is_checked_as_asked() {
        let checked = |on_top| {
            menu_bar(on_top, ducktape_host::locale::Tongue::ENGLISH)
                .into_iter()
                .find(|menu| menu.name.as_ref() == "Window")
                .expect("a Window menu")
                .items
                .into_iter()
                .find_map(|item| match &item {
                    MenuItem::Action { name, .. } if name.as_ref() == "Keep on Top" => {
                        Some(item.is_checked())
                    }
                    _ => None,
                })
        };
        assert_eq!(checked(true), Some(true));
        assert_eq!(checked(false), Some(false));
    }

    #[test]
    fn the_window_menu_lists_the_windows_in_every_language() {
        use ducktape_host::locale::Tongue;
        for t in [Tongue::ENGLISH, Tongue::brought("ko")] {
            let listing = menu_bar(false, t).into_iter().filter(|menu| menu.windows);
            assert_eq!(listing.count(), 1);
        }
    }

    #[gpui_kit::test]
    fn tab_in_an_empty_window_moves_focus(cx: &mut gpui_kit::TestAppContext) {
        cx.update(comes);
        let empty = [
            "Ducktape console on_desk desk",
            super::super::layers::CONTEXT,
        ];
        assert!(resolve("tab", &empty, cx).is_none());
    }
}
