//! The app's own keys, a mouse's side buttons among them: gpui actions, bound in one table under key
//! contexts the windows set, and the same actions in the macOS menu bar. `secondary`
//! is ⌘ on a Mac and Ctrl elsewhere; in a page on a Mac, whose ⌘ the web
//! platform hands on as Control, the keys the browser keeps go on ⌃.
//!
//! What decides where a key goes is the key context of the focused element
//! and its parents: a window's root says what it is (`Ducktape`, `console`),
//! whether its network is past the launcher (`on_desk`, in every window: ⌘K
//! works there even with something open), whether the desk's keys reach it
//! (`desk`: the console on the desk, nothing open over it), and whether something is open over it
//! (`overlay`). A bound key runs its action and reaches no key listener, so what wants Tab, which
//! the kit's window root binds, or Escape answers an action in its own part of the window: a menu
//! says `menu`, and Spotlight says `asks` while Tab switches it between Search and Ask.
//! A view's text field takes its claimed keys, and a focused
//! view node the keys it consumes, at the keystroke interceptor, before any binding. An empty window's ↑↓ and Enter are its field's
//! (`layers::EmptyPane` takes them), and Tab there moves focus. A desk window is a
//! pane; an OS window's root is a `WindowRoot`.

use super::entities::{Overlay, Popover};
use super::*;
use crate::ui::layout::{Content, Side};
use ducktape_host::session::TextSize;
use gpui_kit::{Action, Context, KeyBinding, KeyContext, Menu, MenuItem};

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

pub(crate) fn primary_modifier() -> &'static str {
    match mac() {
        true => "cmd",
        false => "ctrl",
    }
}

pub(crate) fn browser_kept_modifier() -> &'static str {
    match (cfg!(target_arch = "wasm32"), on_a_mac_page()) {
        (false, _) => primary_modifier(),
        (true, true) => "cmd",
        (true, false) => "alt",
    }
}

pub(crate) fn held_label(kept: bool) -> &'static str {
    match (mac_labels(), kept && cfg!(target_arch = "wasm32")) {
        (true, false) => "⌘",
        (true, true) => "⌃",
        (false, false) => "Ctrl ",
        (false, true) => "Alt ",
    }
}

pub(crate) fn kept_by_a_browser(key: &str) -> bool {
    BROWSER_KEPT.contains(&key)
}

const BROWSER_KEPT: [&str; 12] = ["N", "W", "`", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

fn secondary(key: &str) -> &'static str {
    format!("{}-{key}", primary_modifier()).leak()
}

fn kept(key: &str) -> &'static str {
    format!("{}-{key}", browser_kept_modifier()).leak()
}

fn network_modifier() -> &'static str {
    match (mac(), on_a_mac_page()) {
        (true, _) => "ctrl",
        (false, true) => "ctrl-cmd",
        (false, false) => "ctrl-alt",
    }
}

fn network_chord(key: &str) -> &'static str {
    format!("{}-{key}", network_modifier()).leak()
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

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = desk, no_json)]
pub(crate) struct PaneToSide(pub(crate) Side);

pub(super) const SIDE_CMD: [(&str, Side); 4] = [
    ("cmd-shift-left", Side::Left),
    ("cmd-shift-right", Side::Right),
    ("cmd-shift-up", Side::Top),
    ("cmd-shift-down", Side::Bottom),
];

pub(super) const SIDE_CTRL_ALT: [(&str, Side); 4] = [
    ("ctrl-alt-h", Side::Left),
    ("ctrl-alt-l", Side::Right),
    ("ctrl-alt-k", Side::Top),
    ("ctrl-alt-j", Side::Bottom),
];

pub(super) const SIDE_MAC_PAGE: [(&str, Side); 4] = [
    ("ctrl-shift-left", Side::Left),
    ("ctrl-shift-right", Side::Right),
    ("ctrl-shift-up", Side::Top),
    ("ctrl-shift-down", Side::Bottom),
];

pub(super) const ALONE_CTRL_ALT: &str = "ctrl-alt-enter";

pub(super) fn side_keys() -> [(&'static str, Side); 4] {
    match (mac(), on_a_mac_page()) {
        (true, _) => SIDE_CMD,
        (false, true) => SIDE_MAC_PAGE,
        (false, false) => SIDE_CTRL_ALT,
    }
}

/// The keys that go back and forward, as every browser of the platform has them.
pub(super) fn step_keys() -> [&'static str; 2] {
    match mac_labels() {
        true => [secondary("["), secondary("]")],
        false => ["alt-left", "alt-right"],
    }
}

pub(super) fn step_labels() -> [&'static str; 2] {
    match mac_labels() {
        true => ["⌘[", "⌘]"],
        false => ["Alt ←", "Alt →"],
    }
}

pub(super) const CONTEXT: &str = "Ducktape";

pub(super) const MENU: &str = "menu";

pub(super) const ASKS: &str = "asks";

pub(crate) fn bind(cx: &mut gpui_kit::App) {
    const DESK: Option<&str> = Some("Ducktape && desk");
    const STEPS: Option<&str> = Some("Ducktape && on_desk && !overlay");
    let [back, forward] = step_keys();
    let mut bindings = vec![
        KeyBinding::new(kept("n"), NewWindow, DESK),
        KeyBinding::new(secondary("/"), OpenHelp, DESK),
        KeyBinding::new(kept("w"), CloseWindow, Some(CONTEXT)),
        KeyBinding::new(secondary("shift-enter"), PaneAlone, DESK),
        KeyBinding::new(kept("`"), CycleForward, DESK),
        KeyBinding::new(kept("~"), CycleForward, DESK),
        KeyBinding::new(kept("shift-`"), CycleBack, DESK),
        KeyBinding::new(kept("shift-~"), CycleBack, DESK),
        KeyBinding::new("ctrl-tab", NextTab, DESK),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, DESK),
        KeyBinding::new(back, GoBack, STEPS),
        KeyBinding::new("mouseback", GoBack, STEPS),
        KeyBinding::new(forward, GoForward, STEPS),
        KeyBinding::new("mouseforward", GoForward, STEPS),
        KeyBinding::new(secondary("k"), ToggleSpotlight, Some("Ducktape && on_desk")),
        KeyBinding::new(secondary("e"), AskSpotlight, Some("Ducktape && on_desk")),
        KeyBinding::new(secondary(","), OpenSettings, Some(CONTEXT)),
        KeyBinding::new("escape", CloseOverlay, Some("Ducktape && overlay")),
        KeyBinding::new("tab", MenuTab, Some(MENU)),
        KeyBinding::new("shift-tab", MenuTabBack, Some(MENU)),
        KeyBinding::new("tab", SwitchMode, Some(ASKS)),
        KeyBinding::new(secondary("="), TextLarger, None),
        KeyBinding::new(secondary("+"), TextLarger, None),
        KeyBinding::new(secondary("-"), TextSmaller, None),
        KeyBinding::new(secondary("0"), TextReset, None),
    ];
    if !cfg!(target_arch = "wasm32") {
        bindings.push(KeyBinding::new(secondary("q"), Quit, None));
    }
    for (stroke, side) in side_keys() {
        bindings.push(KeyBinding::new(stroke, PaneToSide(side), DESK));
    }
    if !mac_labels() {
        bindings.push(KeyBinding::new(ALONE_CTRL_ALT, PaneAlone, DESK));
    }
    if super::windows::can_keep_above(cx) {
        bindings.push(KeyBinding::new(
            secondary("shift-t"),
            KeepOnTop,
            Some(CONTEXT),
        ));
    }
    for nth in 0..9 {
        bindings.push(KeyBinding::new(
            kept(&(nth + 1).to_string()),
            FocusPane(nth),
            DESK,
        ));
        bindings.push(KeyBinding::new(
            network_chord(&(nth + 1).to_string()),
            SwitchNetwork(nth),
            Some("Ducktape && on_desk"),
        ));
    }
    cx.bind_keys(bindings);
}

pub(crate) fn menus(on_top: bool, cx: &mut gpui_kit::App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    cx.set_menus(menu_bar(on_top, ducktape_host::locale::Tongue::of(cx)));
}

fn menu_bar(on_top: bool, t: ducktape_host::locale::Tongue) -> Vec<Menu> {
    vec![
        Menu::new("Ducktape").items([
            MenuItem::action(t.says("Settings…", "설정…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(t.says("Quit Ducktape", "Ducktape 종료"), Quit),
        ]),
        Menu::new(t.says("View", "보기")).items([
            MenuItem::action(t.says("Search", "검색"), ToggleSpotlight),
            MenuItem::action(t.says("Ask an Agent", "에이전트에게 묻기"), AskSpotlight),
            MenuItem::separator(),
            MenuItem::action(t.says("Larger Text", "글자 크게"), TextLarger),
            MenuItem::action(t.says("Smaller Text", "글자 작게"), TextSmaller),
            MenuItem::action(t.says("Default Text Size", "기본 글자 크기"), TextReset),
        ]),
        Menu::new(t.says("Window", "윈도우")).windows().items([
            MenuItem::action(t.says("New Window", "새 윈도우"), NewWindow),
            MenuItem::action(t.says("Close", "닫기"), CloseWindow),
            MenuItem::separator(),
            MenuItem::action(t.says("Show Only This Window", "이 창만 보기"), PaneAlone),
            MenuItem::action(
                t.says("Split Left", "왼쪽으로 나누기"),
                PaneToSide(Side::Left),
            ),
            MenuItem::action(
                t.says("Split Right", "오른쪽으로 나누기"),
                PaneToSide(Side::Right),
            ),
            MenuItem::action(t.says("Split Up", "위로 나누기"), PaneToSide(Side::Top)),
            MenuItem::action(
                t.says("Split Down", "아래로 나누기"),
                PaneToSide(Side::Bottom),
            ),
            MenuItem::action(t.says("Keep on Top", "항상 위에"), KeepOnTop).checked(on_top),
            MenuItem::separator(),
            MenuItem::action(t.says("Next Tab", "다음 탭"), NextTab),
            MenuItem::action(t.says("Previous Tab", "이전 탭"), PreviousTab),
            MenuItem::action(t.says("Next Window", "다음 윈도우"), CycleForward),
            MenuItem::action(t.says("Previous Window", "이전 윈도우"), CycleBack),
        ]),
        Menu::new(t.says("Help", "도움말")).items([MenuItem::action(
            t.says("Ducktape Help", "Ducktape 도움말"),
            OpenHelp,
        )]),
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
        let said = t.says(format!("Text size {points}"), format!("글자 크기 {points}"));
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
            .on_action(|_: &gpui_kit::base::input::Copy, window, cx| {
                crate::render::pointer::copy(window, cx)
            })
            .on_action(cx.listener(
                |this, _: &CloseWindow, window, cx| match this.command_w_pane(cx) {
                    Some(index) => this.pane_message(PaneMessage::Close(index), window, cx),
                    None => this.close_by_key(window, cx),
                },
            ))
            .on_action(cx.listener(|this, _: &NewWindow, window, cx| {
                match this.app.windows.read(cx).headless() {
                    true => this.another_window(window, cx),
                    false => this.pane_message(PaneMessage::Another(Content::Empty), window, cx),
                }
            }))
            .on_action(cx.listener(|this, _: &PaneAlone, window, cx| this.pane_alone(window, cx)))
            .on_action(
                cx.listener(|this, PaneToSide(side): &PaneToSide, window, cx| {
                    this.pane_to_side(*side, window, cx)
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
                        windows.update(cx, |windows, cx| windows.ask_spotlight(Some(key), cx))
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
            .on_action(cx.listener(|this, _: &CloseOverlay, _, cx| {
                this.overlays.update(cx, |overlays, cx| {
                    if let Some(open) = *overlays.get() {
                        overlays.close(open, cx);
                    }
                });
            }))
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
        cx.update(bind);
        let desk = "Ducktape console on_desk desk";
        assert_eq!(
            resolve("secondary-n", &[desk], cx).as_deref(),
            Some("desk::NewWindow")
        );
        assert_eq!(
            resolve("secondary-n", &["Ducktape console"], cx),
            None,
            "the launcher"
        );
        assert_eq!(
            resolve("secondary-n", &["Ducktape console on_desk overlay"], cx),
            None,
            "an overlay keeps its keys"
        );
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
        cx.update(bind);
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
        cx.update(bind);
        let [back, forward] = step_keys();
        for (stroke, action) in [
            (back, "desk::GoBack"),
            ("mouseback", "desk::GoBack"),
            (forward, "desk::GoForward"),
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
        cx.update(bind);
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
        cx.update(bind);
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
        cx.update(bind);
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

    #[gpui_kit::test]
    fn the_split_chords_answer_on_the_desk_only(cx: &mut gpui_kit::TestAppContext) {
        cx.update(bind);
        let desk = "Ducktape console on_desk desk";
        for (stroke, side) in side_keys() {
            assert_eq!(
                resolve(stroke, &[desk], cx).as_deref(),
                Some("desk::PaneToSide"),
                "{stroke}: {side:?}"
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
                resolve(ALONE_CTRL_ALT, &[desk], cx).as_deref(),
                Some("desk::PaneAlone")
            );
        }
    }

    #[gpui_kit::test]
    fn no_desk_chord_takes_a_key_gnome_or_text_editing_owns(cx: &mut gpui_kit::TestAppContext) {
        cx.update(bind);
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
        for (stroke, _) in SIDE_CTRL_ALT {
            assert!(!owned.iter().any(|it| it == stroke), "{stroke}");
        }
    }

    #[gpui_kit::test]
    fn the_network_keys_answer_past_the_launcher_beside_the_pane_keys(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(bind);
        let desk = "Ducktape console on_desk desk";
        for nth in 1..=9 {
            let place = nth.to_string();
            let network = network_chord(&place);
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
                resolve(kept(&place), &[desk], cx).as_deref(),
                Some("desk::FocusPane"),
                "{place}"
            );
        }
    }

    #[gpui_kit::test]
    fn the_text_size_keys_answer_on_every_screen(cx: &mut gpui_kit::TestAppContext) {
        cx.update(bind);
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
        cx.update(bind);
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
        assert_eq!(resolve("secondary-t", &["Ducktape"], cx), None);
    }

    #[test]
    fn the_window_menus_keep_on_top_is_checked_as_asked() {
        let checked = |on_top| {
            menu_bar(on_top, ducktape_host::locale::Tongue::English)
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
        for t in [Tongue::English, Tongue::Korean] {
            let listing = menu_bar(false, t).into_iter().filter(|menu| menu.windows);
            assert_eq!(listing.count(), 1);
        }
    }

    #[gpui_kit::test]
    fn tab_in_an_empty_window_moves_focus(cx: &mut gpui_kit::TestAppContext) {
        cx.update(bind);
        let empty = [
            "Ducktape console on_desk desk",
            super::super::layers::CONTEXT,
        ];
        assert!(resolve("tab", &empty, cx).is_none());
    }
}
