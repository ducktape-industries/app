//! The shell's tab lists and radio groups are one Tab stop each, WAI-ARIA
//! APG's roving tabindex (`a11y::roving`): Tab lands on the chosen item
//! once, the arrows along the composite move the keys to the next item
//! (wrapping), Home and End to the first and the last. Settings' pages and
//! its radios open or pick what the arrows reach, as a view's do; the
//! Programs rail only moves the keys, and Return opens the program.
use super::*;

fn focus(native: &mut VisualTestContext) -> String {
    native.update(|window, cx| {
        draw(window, cx);
        let held = crate::shell::layers::tests::holding(window, cx)
            .unwrap_or_else(|| panic!("no control holds the keys"));
        format!("shell:{}", held.borrow().id)
    })
}

fn tab_round(native: &mut VisualTestContext) -> Vec<String> {
    let mut stops: Vec<String> = Vec::new();
    for _ in 0..60 {
        native.simulate_keystrokes("tab");
        let id = focus(native);
        if stops.contains(&id) {
            return stops;
        }
        stops.push(id);
    }
    panic!("Tab never came back round: {stops:?}");
}

fn tab_to(native: &mut VisualTestContext, id: &str) {
    for _ in 0..60 {
        native.simulate_keystrokes("tab");
        if focus(native) == id {
            return;
        }
    }
    panic!("Tab never reached {id}");
}

fn arrows(native: &mut VisualTestContext, steps: &[(&str, &str)]) {
    for (key, id) in steps {
        native.simulate_keystrokes(key);
        assert_eq!(focus(native), *id, "after {key}");
    }
}

fn under<'a>(stops: &'a [String], prefix: &str) -> Vec<&'a str> {
    stops
        .iter()
        .map(String::as_str)
        .filter(|id| id.starts_with(&format!("shell:{prefix}")))
        .collect()
}

#[gpui_kit::test]
fn settings_pages_are_one_tab_stop_whose_arrows_open_the_next(cx: &mut TestAppContext) {
    let settings = Overlay::Settings(SettingsPage::Appearance);
    let (_view, mut native) = open((seeds::desk(), settings), cx);
    native.update(draw);
    let stops = tab_round(&mut native);
    assert_eq!(
        under(&stops, "settings/"),
        ["shell:settings/appearance"],
        "{stops:?}"
    );
    tab_to(&mut native, "shell:settings/appearance");
    arrows(
        &mut native,
        &[
            ("down", "shell:settings/notifications"),
            ("down", "shell:settings/updates"),
            ("up", "shell:settings/notifications"),
            ("end", "shell:settings/about"),
            ("down", "shell:settings/appearance"),
            ("up", "shell:settings/about"),
            ("home", "shell:settings/appearance"),
        ],
    );
}

#[gpui_kit::test]
fn a_settings_radio_group_is_one_tab_stop_whose_arrows_pick(cx: &mut TestAppContext) {
    let mut seed = seeds::desk();
    seed.prefs.appearance = crate::backend::Appearance::Dark;
    seed.roster = crate::runtime::Roster::listing(&["gate-a", "gate-b"]);
    let settings = Overlay::Settings(SettingsPage::Appearance);
    let (view, mut native) = open((seed, settings), cx);
    native.update(draw);
    let stops = tab_round(&mut native);
    assert_eq!(under(&stops, "theme/"), ["shell:theme/Dark"], "{stops:?}");
    tab_to(&mut native, "shell:theme/Dark");
    arrows(
        &mut native,
        &[
            ("right", "shell:theme/System"),
            ("right", "shell:theme/Light"),
            ("left", "shell:theme/System"),
            ("home", "shell:theme/Light"),
            ("end", "shell:theme/System"),
        ],
    );
    let appearance = view.read_with(&native, |view, cx| view.app.prefs.read(cx).get().appearance);
    assert_eq!(
        appearance,
        crate::backend::Appearance::System,
        "the arrows picked it"
    );
    tab_to(&mut native, "shell:settings/appearance");
    arrows(&mut native, &[("down", "shell:settings/notifications")]);
    let stops = tab_round(&mut native);
    for group in [
        "notify/front/",
        "notify/view/gate-a/",
        "notify/view/gate-b/",
    ] {
        assert_eq!(under(&stops, group).len(), 1, "{group}: {stops:?}");
    }
}

#[gpui_kit::test]
fn a_click_on_the_settings_layout_row_saves_it(cx: &mut TestAppContext) {
    use crate::backend::{Layout, load_layout};
    let settings = Overlay::Settings(SettingsPage::Appearance);
    let (view, mut native) = open((seeds::desk(), settings), cx);
    native.update(draw);
    tab_to(&mut native, "shell:layout/Menu bar");
    let nodes = native.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    let app = entities(&view, &mut native);
    let before = native.update(|_, cx| app.prefs.read(cx).get().layout);
    assert_ne!(before, Some(Layout::Sidebar));
    let sidebar = find(&nodes, "RadioButton", "Sidebar");
    let at = |n: usize| sidebar["bounds"][n].as_f64().unwrap() as f32;
    native.simulate_click(
        gpui_kit::point(px((at(0) + at(2)) / 2.), px((at(1) + at(3)) / 2.)),
        gpui_kit::Modifiers::none(),
    );
    let layout = native.update(|_, cx| app.prefs.read(cx).get().layout);
    assert_eq!(layout, Some(Layout::Sidebar));
    assert_eq!(
        load_layout(),
        Some(Layout::Sidebar),
        "never reached the file"
    );
}

#[gpui_kit::test]
fn a_click_on_the_settings_web_links_row_saves_it(cx: &mut TestAppContext) {
    use crate::backend::{WebLinks, load_web_links};
    let settings = Overlay::Settings(SettingsPage::Appearance);
    let (view, mut native) = open((seeds::desk(), settings), cx);
    native.update(draw);
    tab_to(&mut native, "shell:web_links/ducktape");
    let nodes = native.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    let app = entities(&view, &mut native);
    let before = native.update(|_, cx| app.prefs.read(cx).get().web_links);
    assert_eq!(before, WebLinks::Ducktape, "web links start in ducktape");
    let browser = find(&nodes, "RadioButton", "My browser");
    let at = |n: usize| browser["bounds"][n].as_f64().unwrap() as f32;
    native.simulate_click(
        gpui_kit::point(px((at(0) + at(2)) / 2.), px((at(1) + at(3)) / 2.)),
        gpui_kit::Modifiers::none(),
    );
    let web_links = native.update(|_, cx| app.prefs.read(cx).get().web_links);
    assert_eq!(web_links, WebLinks::SystemBrowser);
    assert_eq!(
        load_web_links(),
        WebLinks::SystemBrowser,
        "never reached the file"
    );
}

#[gpui_kit::test]
fn the_layout_cards_are_one_tab_stop_whose_arrows_pick_and_enter_continues(
    cx: &mut TestAppContext,
) {
    use crate::backend::{Layout, load_layout};
    let (view, mut native) = open(seeds::layout_step(), cx);
    native.update(draw);
    let stops = tab_round(&mut native);
    assert_eq!(
        under(&stops, "layout-cards/"),
        ["shell:layout-cards/Menu bar"],
        "{stops:?}"
    );
    tab_to(&mut native, "shell:layout-cards/Menu bar");
    arrows(
        &mut native,
        &[
            ("right", "shell:layout-cards/Sidebar"),
            ("right", "shell:layout-cards/Headless"),
            ("right", "shell:layout-cards/Menu bar"),
            ("left", "shell:layout-cards/Headless"),
            ("home", "shell:layout-cards/Menu bar"),
            ("end", "shell:layout-cards/Headless"),
            ("left", "shell:layout-cards/Sidebar"),
        ],
    );
    assert_eq!(load_layout(), None, "an arrow saved the pick");
    native.simulate_keystrokes("enter");
    let app = entities(&view, &mut native);
    let now = native.update(|_, cx| (*app.screen.read(cx).get(), app.prefs.read(cx).get().layout));
    assert_eq!(now, (Screen::Desk, Some(Layout::Sidebar)));
    assert_eq!(load_layout(), Some(Layout::Sidebar));
}

#[gpui_kit::test]
fn the_programs_rail_is_one_tab_stop_whose_arrows_move_the_keys(cx: &mut TestAppContext) {
    let mut seed = seeds::desk();
    seed.roster = crate::runtime::Roster::listing(&["gate-a", "gate-b", "gate-c"]);
    let (view, mut native) = open(seed, cx);
    super::activate(&mut native);
    native.update(draw);
    let stops = tab_round(&mut native);
    assert_eq!(under(&stops, "rail/"), ["shell:rail/gate-a"], "{stops:?}");
    tab_to(&mut native, "shell:rail/gate-a");
    let panes = |native: &mut VisualTestContext| {
        view.read_with(native, |view, cx| {
            let layout = view.layout(cx);
            layout
                .panes
                .iter()
                .map(|pane| pane.program)
                .collect::<Vec<_>>()
        })
    };
    let before = panes(&mut native);
    arrows(
        &mut native,
        &[
            ("right", "shell:rail/gate-b"),
            ("end", "shell:rail/gate-c"),
            ("right", "shell:rail/gate-a"),
            ("left", "shell:rail/gate-c"),
            ("home", "shell:rail/gate-a"),
            ("right", "shell:rail/gate-b"),
        ],
    );
    assert_eq!(panes(&mut native), before, "the arrows opened nothing");
    native.simulate_keystrokes("tab");
    native.simulate_keystrokes("shift-tab");
    assert_eq!(focus(&mut native), "shell:rail/gate-a");
}

#[gpui_kit::test]
fn the_sidebar_is_one_tab_stop_whose_up_and_down_move_the_keys(cx: &mut TestAppContext) {
    use crate::ui::layout::HELP;
    let seed = super::sidebar::sidebar(
        &["rove-a", "rove-b"],
        &[("rove-a", Some("one")), ("rove-a", None), (HELP, None)],
    );
    let (view, mut native) = open(seed, cx);
    super::activate(&mut native);
    native.update(draw);
    let at: Vec<u64> = view.read_with(&native, |view, cx| {
        view.layout(cx)
            .panes
            .iter()
            .map(|pane| pane.instance)
            .collect()
    });
    let (one, two, help) = (
        format!("shell:rail/rove-a/{}", at[0]),
        format!("shell:rail/rove-a/{}", at[1]),
        format!("shell:rail-help/{}", at[2]),
    );
    let stops = tab_round(&mut native);
    let listed: Vec<&String> = stops
        .iter()
        .filter(|id| id.starts_with("shell:rail/") || id.starts_with("shell:rail-help/"))
        .collect();
    assert_eq!(listed, [&help], "{stops:?}");
    tab_to(&mut native, &help);
    let panes = |native: &mut VisualTestContext| {
        view.read_with(native, |view, cx| {
            let layout = view.layout(cx);
            (layout.panes.len(), layout.focused)
        })
    };
    let before = panes(&mut native);
    arrows(
        &mut native,
        &[
            ("up", "shell:rail/rove-b"),
            ("up", &two),
            ("up", &one),
            ("home", "shell:rail/rove-a"),
            ("up", &help),
            ("down", "shell:rail/rove-a"),
            ("end", &help),
            ("home", "shell:rail/rove-a"),
            ("down", &one),
        ],
    );
    assert_eq!(panes(&mut native), before, "the arrows opened nothing");
    let enter = |native: &mut VisualTestContext| {
        let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
        native.simulate_event(gpui_kit::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        native.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    };
    enter(&mut native);
    assert_eq!(
        panes(&mut native),
        (3, 0),
        "Return brought the window forward"
    );
    tab_to(&mut native, &one);
    arrows(
        &mut native,
        &[("down", &two), ("down", "shell:rail/rove-b")],
    );
    enter(&mut native);
    let programs: Vec<&str> = view.read_with(&native, |view, cx| {
        view.layout(cx)
            .panes
            .iter()
            .map(|pane| pane.program)
            .collect()
    });
    assert!(
        programs.contains(&"rove-b"),
        "Return opened it: {programs:?}"
    );
}
