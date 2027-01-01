//! Whatever opens over the desk takes the keys as it opens, and gives them
//! back as it closes (docs/ax.md §3): the dialogs on a scrim and the
//! menus hanging from the bar alike, and one giving way to the next. A menu
//! the keys leave closes, and leaves them where they went.
use super::super::layers::tests::{line, open_now, pane, pop_out};
use super::super::{PaneMessage, WindowKey, WindowKind};
use super::*;
use crate::runtime::consent;
use ducktape_host::locale::{InEach, Words};
use gpui_kit::{Pixels, Role};
use view_wire::methods::SlotAskable;

fn focus_inside(window: &mut Window, cx: &mut gpui_kit::App, role: Role, name: &str) -> bool {
    let nodes = crate::shell::layers::tests::natives("shell", window, cx);
    let nodes = nodes.as_array().unwrap();
    let Some(card) = nodes
        .iter()
        .find(|node| node["role"] == format!("{role:?}") && node["name"] == name)
    else {
        return false;
    };
    let card = card["at"].as_str().unwrap_or_default();
    nodes.iter().any(|node| {
        let at = node["at"].as_str().unwrap_or_default();
        node["keys"] == true && (at == card || at.starts_with(&format!("{card}.")))
    })
}

pub(super) fn focused_node(window: &mut Window, cx: &mut gpui_kit::App) -> Option<(Role, String)> {
    let held = crate::shell::layers::tests::holding(window, cx)?;
    let held = held.borrow();
    let name = held.native.label.as_ref().map(ToString::to_string);
    Some((held.native.role?, name.unwrap_or_default()))
}

fn show(view: &Entity<WindowRoot>, native: &mut VisualTestContext, overlay: Option<Overlay>) {
    super::super::layers::tests::show(view, overlay, native);
    native.update(draw);
    native.update(draw);
}

fn two_networks() -> Seed {
    seeds::with_another(seeds::desk())
}

#[gpui_kit::test]
fn every_overlay_takes_the_keys_as_it_opens_and_gives_them_back(cx: &mut TestAppContext) {
    let overlays = [
        (Overlay::Spotlight, Role::Dialog, "Search"),
        (Overlay::Approve, Role::Dialog, "Add a device"),
        (
            Overlay::Settings(SettingsPage::Appearance),
            Role::Dialog,
            "Settings",
        ),
    ]
    .into_iter()
    .chain(MENUS);
    for (overlay, role, name) in overlays {
        let (view, mut native) = open(two_networks(), cx);
        native.update(draw);
        native.simulate_keystrokes("tab");
        let before = native.update(|window, cx| {
            draw(window, cx);
            window.focused(cx)
        });
        assert!(before.is_some());
        show(&view, &mut native, Some(overlay));
        native.update(|window, cx| {
            assert!(
                focus_inside(window, cx, role, name),
                "{name} took no keys: {:?}",
                focused_node(window, cx)
            );
        });
        native.simulate_keystrokes("escape");
        native.update(draw);
        native.update(|window, cx| {
            draw(window, cx);
            assert_eq!(window.focused(cx), before, "{name} kept the keys");
        });
    }

    let (view, mut native) = open(seeds::desk(), cx);
    native.update(draw);
    native.simulate_keystrokes("tab");
    let before = native.update(|window, cx| {
        draw(window, cx);
        window.focused(cx)
    });
    show(
        &view,
        &mut native,
        Some(Overlay::Menu(Popover::Notifications)),
    );
    show(
        &view,
        &mut native,
        Some(Overlay::Settings(SettingsPage::Appearance)),
    );
    native.update(|window, cx| assert!(focus_inside(window, cx, Role::Dialog, "Settings")));
    native.simulate_keystrokes("escape");
    native.update(draw);
    native.update(|window, cx| {
        draw(window, cx);
        assert_eq!(window.focused(cx), before);
    });
}

const MENUS: [(Overlay, Role, &str); 4] = [
    (
        Overlay::Menu(Popover::NetworkTile(1)),
        Role::Menu,
        "Workspace",
    ),
    (
        Overlay::Menu(Popover::Node),
        Role::Dialog,
        "Computer status",
    ),
    (Overlay::Menu(Popover::Account), Role::Dialog, "Account"),
    (
        Overlay::Menu(Popover::Notifications),
        Role::Dialog,
        "Notifications",
    ),
];

#[gpui_kit::test]
fn a_menu_closes_when_the_keys_leave_it(cx: &mut TestAppContext) {
    for (overlay, role, name) in MENUS {
        for (out, presses) in [("shift-tab", 1), ("tab", 30)] {
            let (view, mut native) = open(two_networks(), cx);
            native.update(draw);
            show(
                &view,
                &mut native,
                Some(Overlay::Settings(SettingsPage::Appearance)),
            );
            show(&view, &mut native, None);
            show(&view, &mut native, Some(overlay));
            native.update(|window, cx| {
                assert!(focus_inside(window, cx, role, name), "{name} took no keys");
            });
            let mut left = 0;
            while open_now(&view, &mut native).is_some() && left < presses {
                native.simulate_keystrokes(out);
                native.update(draw);
                native.update(draw);
                left += 1;
            }
            assert_eq!(open_now(&view, &mut native), None, "{out} out of {name}");
            let (keys, root) = native.update(|window, cx| {
                draw(window, cx);
                (window.focused(cx), view.read(cx).focus.clone())
            });
            assert!(
                keys.is_some() && keys != Some(root),
                "{out} out of {name}: the keys went where {out} took them"
            );
        }
    }
}

#[gpui_kit::test]
fn a_click_outside_a_menu_closes_it(cx: &mut TestAppContext) {
    for (overlay, _, name) in MENUS {
        let (view, mut native) = open(two_networks(), cx);
        super::activate(&mut native);
        native.update(draw);
        show(&view, &mut native, Some(overlay));
        native.simulate_click(
            gpui_kit::point(px(640.), px(790.)),
            gpui_kit::Modifiers::none(),
        );
        native.update(draw);
        assert_eq!(open_now(&view, &mut native), None, "a click under {name}");

        show(&view, &mut native, Some(overlay));
        let nodes = native.update(|window, cx| {
            draw(window, cx);
            crate::shell::layers::tests::natives("shell", window, cx)
        });
        let bar = find(&nodes, "Navigation", "Workspaces and programs");
        let at = |n: usize| bar["bounds"][n].as_f64().unwrap() as f32;
        native.simulate_click(
            gpui_kit::point(px(at(0) + 3.), px((at(1) + at(3)) / 2.)),
            gpui_kit::Modifiers::none(),
        );
        native.update(draw);
        native.update(draw);
        assert_eq!(open_now(&view, &mut native), None, "a click beside {name}");
    }
}

#[gpui_kit::test]
fn a_menu_opened_from_another_takes_the_keys(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    native.update(draw);
    show(&view, &mut native, Some(Overlay::Menu(Popover::Account)));
    native.update(|window, cx| press("sidebar", "rail-notifications", window, cx));
    native.update(draw);
    native.update(draw);
    let bell = Overlay::Menu(Popover::Notifications);
    assert_eq!(open_now(&view, &mut native), Some(bell));
    native.update(|window, cx| {
        assert!(
            focus_inside(window, cx, Role::Dialog, "Notifications"),
            "{:?}",
            focused_node(window, cx)
        )
    });
}

#[gpui_kit::test]
fn tab_scrolls_a_settings_row_below_the_fold_into_view(cx: &mut TestAppContext) {
    let notifications = || {
        (
            seeds::desk(),
            Overlay::Settings(SettingsPage::Notifications),
        )
    };
    let (_view, native) = open(notifications(), cx);
    native.simulate_resize(size(px(1280.), px(360.)));

    let (_view, mut native) = open(notifications(), cx);
    native.update(draw);
    native.simulate_keystrokes("tab");
    let (keys, nodes) = native.update(|window, cx| {
        draw(window, cx);
        let nodes = crate::shell::layers::tests::natives("shell", window, cx);
        (window.focused(cx), nodes)
    });
    let words = find(&nodes, "Label", "While Ducktape is in front");
    let at = |n: usize| words["bounds"][n].as_f64().unwrap() as f32;
    native.simulate_click(
        gpui_kit::point(px(at(0) + 4.), px(at(1) + 4.)),
        gpui_kit::Modifiers::none(),
    );
    native.update(|window, cx| {
        draw(window, cx);
        assert!(keys.is_some());
        assert_eq!(window.focused(cx), keys, "a press on a row took the keys");
    });
}

fn bar_button(native: &mut VisualTestContext, id: &str) -> gpui_kit::Point<Pixels> {
    let nodes = native.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    let id = format!("shell:{id}");
    let button = nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == id)
        .unwrap_or_else(|| panic!("missing {id} in {nodes}"));
    let at = |n: usize| button["bounds"][n].as_f64().unwrap() as f32;
    gpui_kit::point(px((at(0) + at(2)) / 2.), px((at(1) + at(3)) / 2.))
}

#[gpui_kit::test]
fn a_menu_left_by_tab_does_not_pull_the_keys_back(cx: &mut TestAppContext) {
    for (overlay, role, name) in MENUS {
        let (view, mut native) = open(two_networks(), cx);
        let root = native.update(|window, cx| {
            draw(window, cx);
            view.read(cx).focus.clone()
        });
        show(&view, &mut native, Some(overlay));
        native.update(|window, cx| {
            assert!(focus_inside(window, cx, role, name), "{name} took no keys")
        });
        let mut presses = 0;
        while open_now(&view, &mut native).is_some() && presses < 30 {
            native.simulate_keystrokes("tab");
            presses += 1;
        }
        assert_eq!(open_now(&view, &mut native), None, "tab out of {name}");
        let went = native.update(|window, cx| window.focused(cx));
        native.update(draw);
        native.update(draw);
        native.update(|window, cx| {
            draw(window, cx);
            assert!(
                went.is_some() && went != Some(root),
                "{name}: the keys went nowhere"
            );
            assert_eq!(window.focused(cx), went, "{name}: the close moved the keys");
            let (role, focused) = focused_node(window, cx).expect("nothing has the keys");
            assert!(
                role == Role::Button || role == Role::Tab,
                "{name}: the keys went to {role:?} {focused}"
            );
        });
    }
}

#[gpui_kit::test]
fn opening_a_menu_does_not_close_it(cx: &mut TestAppContext) {
    for (overlay, role, name) in MENUS {
        let (view, mut native) = open(two_networks(), cx);
        super::activate(&mut native);
        native.update(draw);
        show(&view, &mut native, Some(overlay));
        native.run_until_parked();
        native.update(draw);
        assert_eq!(
            open_now(&view, &mut native),
            Some(overlay),
            "{name} closed as it opened"
        );
        native.update(|window, cx| {
            assert!(
                focus_inside(window, cx, role, name),
                "{name}: {:?} has the keys",
                focused_node(window, cx)
            )
        });
    }
}

#[gpui_kit::test]
fn a_press_on_the_menus_own_button_toggles_it_once(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let node = bar_button(&mut native, "rail-connection");
    let press = |native: &mut VisualTestContext, at| {
        native.simulate_click(at, gpui_kit::Modifiers::none());
        native.update(draw);
        native.update(draw);
    };
    let menu = Some(Overlay::Menu(Popover::Node));
    press(&mut native, node);
    assert_eq!(open_now(&view, &mut native), menu, "the first press");
    press(&mut native, node);
    assert_eq!(open_now(&view, &mut native), None, "the second press");
    press(&mut native, node);
    assert_eq!(open_now(&view, &mut native), menu, "the third press");
    let account = bar_button(&mut native, "rail-account");
    press(&mut native, account);
    assert_eq!(
        open_now(&view, &mut native),
        Some(Overlay::Menu(Popover::Account)),
        "a press on the next menu's button"
    );
}

#[gpui_kit::test]
fn a_press_on_ones_name_shows_the_account_views_rows_first_and_each_opens_its_page(
    cx: &mut TestAppContext,
) {
    use crate::shell::halo_log::tests::click;
    use crate::shell::layers::tests::drawn;
    const PROGRAM: &str = "programs";
    let mut seed = seeds::desk();
    seed.account.account = Some(Some((7, "ada".into())));
    let (view, mut native) = open(seed, cx);
    super::activate(&mut native);
    let app = entities(&view, &mut native);
    let rows = [
        ("Invite someone…", "invites"),
        ("Profile and keys", "account"),
        ("A page of tomorrow", "tomorrow"),
    ];
    let menus = rows.map(|(name, route)| {
        format!(r#"{{"menu":"account","route":"{route}","icon":"icons/bot.svg","name":"{name}"}}"#)
    });
    let menus = format!("[{}]", menus.join(","));
    let says = [
        ("name", "Account"),
        ("group", "Settings"),
        ("menus", menus.as_str()),
    ];
    crate::runtime::seat_saying_for_test(&app.net.network, PROGRAM, &says);
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    native.run_until_parked();
    for (row, section) in rows {
        let name = bar_button(&mut native, "rail-account");
        native.simulate_click(name, gpui_kit::Modifiers::none());
        native.run_until_parked();
        let shown: Vec<String> = (drawn(&mut native).into_iter())
            .filter(|(role, ..)| role == "MenuItem")
            .map(|(_, name, _)| name)
            .collect();
        assert_eq!(shown[..3], rows.map(|(row, _)| row));
        click(&mut native, row);
        assert_eq!(open_now(&view, &mut native), None, "{row} left its menu");
        let instance = view.read_with(&native, |view, cx| {
            let layout = view.layout(cx);
            let mut panes = layout.panes.iter();
            let pane = panes.find(|pane| pane.program() == Some(PROGRAM));
            pane.map(|pane| pane.instance)
        });
        let instance = instance.expect("a pane on the desk");
        assert_eq!(
            crate::runtime::take_route(&app.net.network, PROGRAM, instance).as_deref(),
            Some(section),
            "{row}"
        );
    }
}

#[gpui_kit::test]
fn web_settings_draws_controls_over_the_same_desk_and_reopens_the_last_page(
    cx: &mut TestAppContext,
) {
    use ducktape_host::contract::testing::{TestHost, host_for_test};
    let (view, mut native) = open(seeds::desk(), cx);
    host_for_test(TestHost::OverCurrent);
    super::activate(&mut native);
    let desk = native.update(|_, cx| view.read(cx).desk.clone());
    let gear = bar_button(&mut native, "settings");
    native.simulate_click(gear, gpui_kit::Modifiers::none());
    native.run_until_parked();
    native.update(draw);
    native.update(|window, cx| {
        draw(window, cx);
        let nodes = crate::shell::layers::tests::natives("shell", window, cx);
        find(&nodes, "Button", "Close settings");
        find(&nodes, "RadioGroup", "Theme");
        assert!(focus_inside(window, cx, Role::Dialog, "Settings"));
    });
    let notifications = bar_button(&mut native, "settings/notifications");
    native.simulate_click(notifications, gpui_kit::Modifiers::none());
    native.update(draw);
    native.simulate_keystrokes("escape");
    native.update(draw);
    assert_eq!(open_now(&view, &mut native), None);
    native.simulate_click(gear, gpui_kit::Modifiers::none());
    native.run_until_parked();
    native.update(draw);
    native.update(|window, cx| {
        draw(window, cx);
        let nodes = crate::shell::layers::tests::natives("shell", window, cx);
        find(&nodes, "Switch", "Desktop banners");
        assert_eq!(view.read(cx).desk, desk);
    });
    let close = bar_button(&mut native, "settings-close");
    native.simulate_click(close, gpui_kit::Modifiers::none());
    native.update(draw);
    assert_eq!(open_now(&view, &mut native), None);
}

#[gpui_kit::test]
fn a_menu_hangs_four_pixels_under_the_bar_at_every_scale(cx: &mut TestAppContext) {
    for (overlay, name) in [
        (Overlay::Menu(Popover::Node), "node-status"),
        (Overlay::Menu(Popover::Notifications), "notifications"),
    ] {
        let bar = seeds::desk().drawn_as(DrawnLayout::Bar);
        let (_view, mut native) = open((bar, overlay), cx);
        for scale in [1., 2.] {
            let window = native.update(|window, _| window.window_handle());
            native.simulate_window_scale_factor_change(window, scale);
            native.update(draw);
            let card = crate::shell::layers::tests::edges(&mut native, name);
            assert_eq!(card[1], 40, "{name} at {scale}x: {card:?}");
        }
    }
}

fn ask(
    view: &Entity<WindowRoot>,
    native: &mut VisualTestContext,
    program: &'static str,
    said: &str,
) -> consent::Told {
    let told = consent::queue(program, 0, saying(said)).expect("queued");
    sync(view, native);
    told
}

/// A card whose first line is `said`.
fn saying(said: &str) -> InEach<consent::Card> {
    InEach::made(|_| consent::Card {
        head: Words::as_is(said.to_owned()),
        verb: Words::as_is("Approve"),
        ..Default::default()
    })
}

fn fronts(said: &str) -> bool {
    consent::front().is_some_and(|(_, words)| words == saying(said))
}

/// The console's card synced to the consent queue (`Windows::sync_consent`),
/// then the draw that shows it and the one after the keys enter it.
fn sync(view: &Entity<WindowRoot>, native: &mut VisualTestContext) {
    let app = super::super::layers::tests::entities(view, native);
    app.windows
        .update(native, |windows, cx| windows.sync_consent(cx));
    native.run_until_parked();
    native.update(draw);
    native.update(draw);
}

fn shows(native: &mut VisualTestContext, said: &str) -> bool {
    let nodes = native.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    nodes
        .as_array()
        .unwrap()
        .iter()
        .any(|node| node["name"] == said)
}

/// Tab from the card itself: Cancel, then Approve.
fn to_approve(native: &mut VisualTestContext) {
    for name in ["Cancel", "Approve"] {
        native.simulate_keystrokes("tab");
        native.update(draw);
        let focused = native.update(focused_node);
        assert_eq!(focused, Some((Role::Button, name.to_owned())));
    }
}

fn comes_to_approve(native: &mut VisualTestContext) -> gpui_kit::Point<Pixels> {
    let at = bar_button(native, "consent-approve");
    let beside = gpui_kit::point(px(1.), px(1.));
    for passes in [beside, at] {
        native.simulate_mouse_move(passes, None, gpui_kit::Modifiers::none());
        native.run_until_parked();
    }
    at
}

fn read_and_pressed(name: &str, native: &mut VisualTestContext) {
    use gpui_kit::accesskit;
    native.update(|window, _| window.simulate_a11y());
    native.update(draw);
    native.update(|window, cx| {
        let tree = window.sent_a11y_tree().expect("a tree");
        let is_it = |node: &accesskit::Node| node.label() == Some(name);
        let mut nodes = tree.nodes.iter();
        let found = nodes.find(|(_, node)| (node.role() == accesskit::Role::Button) & is_it(node));
        let press = accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: found.map(|(id, _)| *id).expect("the button is told"),
            data: None,
        };
        window.simulate_a11y_action(press, cx);
    });
    native.run_until_parked();
}

fn taps(at: gpui_kit::Point<Pixels>, native: &mut VisualTestContext) {
    use gpui_kit::{TouchEvent, TouchPhase};
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        native.simulate_event(TouchEvent {
            phase,
            position: at,
            ..Default::default()
        });
    }
    let a_moment = std::time::Duration::from_secs(1);
    native.executor().advance_clock(a_moment);
    native.update(draw);
}

fn answered(told: &mut consent::Told) -> Option<bool> {
    futures::FutureExt::now_or_never(told.answer()).flatten()
}

fn approved(told: &mut consent::Told) -> bool {
    answered(told) == Some(true)
}

/// A view in a window of its own, as a call is: its window, brought to the front, and its instance.
fn popped_out(
    program: &'static str,
    view: &Entity<WindowRoot>,
    native: &mut VisualTestContext,
) -> (WindowKey, VisualTestContext, u64) {
    let app = super::super::layers::tests::entities(view, native);
    let console = (app.windows).read_with(native, |windows, _| windows.console());
    crate::runtime::seat_drawing_for_test(&app.net.network, program, 400, line("a call"));
    pane(view, PaneMessage::Select(program), native);
    let (key, handle, root) = pop_out(&app, console.expect("the console"), view, native);
    let instance = root.read_with(native, |root, cx| root.layout(cx).panes[0].instance);
    let mut window = VisualTestContext::from_window(handle, native);
    super::activate(&mut window);
    (key, window, instance)
}

fn waits(view: Option<u64>) -> bool {
    consent::askers().iter().any(|asker| asker.view == view)
}

/// Escape is heard by the window the person is in, so a card anywhere else stays under it, and a
/// call's window hid the console that had its card.
#[gpui_kit::test]
fn a_card_stands_in_the_window_its_view_has_and_hears_escape_and_approve_there(
    cx: &mut TestAppContext,
) {
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    let (popped, mut window, instance) = popped_out("consent-call", &view, &mut native);
    let (here, elsewhere) = ("Let it use your camera?", "chat asks to suspend agent #3.");
    let other = ask(&view, &mut native, "chat", elsewhere);
    let asked = |native: &mut VisualTestContext| {
        let told = consent::queue("consent-call", instance, saying(here)).expect("queued");
        sync(&view, native);
        told
    };

    let mut told = asked(&mut native);
    assert!(shows(&mut window, here), "no card where its view stands");
    assert!(!shows(&mut native, here), "the card stands in the console");
    assert!(
        shows(&mut native, elsewhere),
        "one ask holds back another's"
    );
    assert!(!shows(&mut window, elsewhere));
    let front = app.windows.read_with(&native, |windows, _| windows.front());
    assert_eq!(front, Some(popped), "an ask raised a window");
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert_eq!(answered(&mut told), Some(false), "Escape did not refuse it");
    assert!(!shows(&mut window, here), "the card stayed on Escape");

    let mut told = asked(&mut native);
    let at = comes_to_approve(&mut window);
    window.simulate_click(at, gpui_kit::Modifiers::none());
    window.run_until_parked();
    assert!(approved(&mut told), "Approve did not answer its own ask");
    assert!(!shows(&mut window, here));
    assert!(waits(Some(0)), "the console's ask was answered too");
    assert!(shows(&mut native, elsewhere));
    drop(other);
}

#[gpui_kit::test]
fn a_press_answers_no_question_another_window_may_lie_over(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    let _call = popped_out("consent-covers", &view, &mut native);
    let mut told = ask(&view, &mut native, "chat", "chat asks to suspend agent #3.");
    let at = comes_to_approve(&mut native);
    let mut pressed = |native: &mut VisualTestContext| {
        native.simulate_click(at, gpui_kit::Modifiers::none());
        native.run_until_parked();
        answered(&mut told)
    };

    assert_eq!(pressed(&mut native), None, "answered from behind the call");
    let (front, console) = app
        .windows
        .read_with(&native, |windows, _| (windows.front(), windows.console()));
    assert_eq!(
        front, console,
        "the press did not bring the question forward"
    );
    native.update(|window, _| window.refresh());
    native.run_until_parked();
    assert_eq!(
        pressed(&mut native),
        None,
        "answered before it was seen in front"
    );
    native.update(|window, cx| _ = window.simulate_next_frame(cx));
    native.run_until_parked();
    assert_eq!(pressed(&mut native), Some(true));
}

fn tabs_to(name: &str, native: &mut VisualTestContext) {
    let button = Some((Role::Button, name.to_owned()));
    for _ in 0..20 {
        native.simulate_keystrokes("tab");
        if native.update(focused_node) == button {
            return;
        }
    }
    panic!("no Tab came to {name}");
}

#[gpui_kit::test]
fn a_key_answers_no_question_another_window_may_lie_over(cx: &mut TestAppContext) {
    use crate::shell::layers::tests::press;
    let (view, mut native) = open(seeds::desk(), cx);
    let app = entities(&view, &mut native);
    super::keeps_away(&app, &mut native);
    let _call = popped_out("forget-covers", &view, &mut native);
    let networks = Overlay::Settings(SettingsPage::Networks);
    show(&view, &mut native, Some(networks));
    press("Open away", &mut native);
    press("Forget away", &mut native);
    tabs_to("Forget this workspace", &mut native);
    let mut pressed = || {
        key(&mut native, true, false);
        key(&mut native, false, false);
        native.run_until_parked();
        super::kept_networks(&app, &native)
    };
    assert_eq!(pressed(), ["away"], "forgotten from behind the call");
    assert_eq!(pressed(), [""; 0], "the question is in sight now");
}

#[gpui_kit::test]
fn a_card_goes_unanswered_with_its_view_from_a_window_of_its_own_to_the_console(
    cx: &mut TestAppContext,
) {
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    let (popped, mut window, instance) = popped_out("consent-moves", &view, &mut native);
    let said = "Let it use your microphone?";
    let told = consent::queue("consent-moves", instance, saying(said)).expect("queued");
    sync(&view, &mut native);
    assert!(shows(&mut window, said));

    app.windows
        .update(&mut native, |windows, cx| windows.pop_in(popped, cx));
    native.run_until_parked();
    assert!(waits(Some(instance)), "the move refused it");
    assert!(
        shows(&mut native, said),
        "the card did not go with its view"
    );
    drop(told);
}

/// Two networks each have a console, and whatever moves in the one in front asks again where every
/// card stands: one that jumped there would take the keys from what is being written.
#[gpui_kit::test]
fn a_card_stays_in_its_views_console_as_another_networks_comes_to_the_front(
    cx: &mut TestAppContext,
) {
    const ASKS: &str = "consent-stays";
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    crate::runtime::seat_drawing_for_test(&app.net.network, ASKS, 400, line("a room"));
    pane(&view, PaneMessage::Select(ASKS), &mut native);
    let instance = view.read_with(&native, |root, cx| {
        let layout = root.layout(cx);
        layout.front_pane().expect("the pane").instance
    });
    let said = "chat asks to suspend agent #3.";
    let told = consent::queue(ASKS, instance, saying(said)).expect("queued");
    sync(&view, &mut native);
    assert!(shows(&mut native, said));

    let in_front = |native: &VisualTestContext| {
        (app.windows).read_with(native, |windows, _| windows.console().expect("a console"))
    };
    let first = in_front(&native);
    app.windows.update(&mut native, |windows, cx| {
        windows.act(ducktape_host::session::NetworkAction::Add, &app.session, cx)
    });
    native.run_until_parked();
    let second = in_front(&native);
    assert_ne!(first, second, "no other console came to the front");
    let (desk, overlays) = app.windows.read_with(&native, |windows, _| {
        let own = windows.own(second).expect("the second console");
        (own.desk.clone(), own.overlays.clone())
    });
    desk.update(&mut native, |desk, cx| {
        desk.moved_by(PaneMessage::Select("consent-elsewhere"), cx)
    });
    native.run_until_parked();
    assert!(waits(Some(instance)), "it was answered for the person");
    assert!(shows(&mut native, said), "the card left its view's console");
    let asked_there = overlays.read_with(&native, |overlays, _| overlays.asking());
    assert_eq!(asked_there, None, "it came up over another network's");
    drop(told);
}

#[gpui_kit::test]
fn a_card_stands_in_its_views_window_where_every_program_has_one(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    let (_, mut window, instance) = popped_out("consent-apart", &view, &mut native);
    app.prefs.update(&mut native, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    native.run_until_parked();
    let said = "Let it use your camera?";
    let told = consent::queue("consent-apart", instance, saying(said)).expect("queued");
    app.windows
        .update(&mut native, |windows, cx| windows.sync_consent(cx));
    native.run_until_parked();
    assert!(shows(&mut window, said), "no card where its view stands");
    let has_another = app.windows.read_with(&native, |windows, _| {
        let mut kinds = windows.by_window().values().map(|own| own.kind);
        kinds.any(|kind| matches!(kind, WindowKind::Dialog(_)))
    });
    assert!(!has_another, "a window opened for the card alone");
    assert!(waits(Some(instance)));
    drop(told);
    app.prefs.update(&mut native, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn settings_networks_add_a_network_opens_connect_beside_this_window(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    let was = app.screen.read_with(&native, |screen, _| *screen.get());
    let (console, network) = (app.windows).read_with(&native, |windows, _| {
        (windows.console(), windows.home().clone())
    });
    show(
        &view,
        &mut native,
        Some(Overlay::Settings(SettingsPage::Networks)),
    );
    let nodes = native.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    let add = find(&nodes, "Button", "Add a workspace…");
    let at = |n: usize| add["bounds"][n].as_f64().unwrap() as f32;
    native.simulate_click(
        gpui_kit::point(px((at(0) + at(2)) / 2.), px((at(1) + at(3)) / 2.)),
        gpui_kit::Modifiers::none(),
    );
    native.run_until_parked();
    let screen = app.screen.read_with(&native, |screen, _| *screen.get());
    assert!(
        screen == was,
        "Add a workspace changed this window's screen"
    );
    let (front, home) = (app.windows).read_with(&native, |windows, _| {
        (windows.console(), windows.home().clone())
    });
    assert_ne!(
        front, console,
        "Add a workspace opened no console of its own"
    );
    assert!(
        home != network,
        "the added console stands on this window's network"
    );
    let connect = (home.screen).read_with(&native, |screen, _| {
        *screen.get() == crate::shell::entities::Screen::Connect
    });
    assert!(connect, "the added console does not show Connect");
}

#[gpui_kit::test]
fn headless_approve_in_the_cards_own_window_answers_it(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    app.prefs.update(&mut native, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    native.run_until_parked();
    let words = saying("chat asks to suspend agent #11.");
    let mut told = consent::queue("chat", 0, words).expect("queued");
    app.windows
        .update(&mut native, |windows, cx| windows.sync_consent(cx));
    native.run_until_parked();
    let (key, handle) = app.windows.read_with(&native, |windows, _| {
        let (key, _) = windows
            .by_window()
            .iter()
            .find(|(_, own)| {
                matches!(
                    own.kind,
                    crate::shell::WindowKind::Dialog(Overlay::Consent(_))
                )
            })
            .expect("the card's window");
        (*key, windows.handles()[key])
    });
    let mut card = VisualTestContext::from_window(handle, &native);
    super::activate(&mut card);
    card.update(draw);
    let nodes = card.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    let approve = find(&nodes, "Button", "Approve");
    let at = |n: usize| approve["bounds"][n].as_f64().unwrap() as f32;
    let none = gpui_kit::Modifiers::none();
    card.simulate_mouse_move(gpui_kit::Point::default(), None, none);
    card.simulate_click(
        gpui_kit::point(px((at(0) + at(2)) / 2.), px((at(1) + at(3)) / 2.)),
        none,
    );
    card.run_until_parked();
    assert!(
        approved(&mut told),
        "Approve in the card's own window did not answer it"
    );
    let left = app
        .windows
        .read_with(&native, |windows, _| windows.by_window().contains_key(&key));
    assert!(!left, "the card's window stayed");
    app.prefs.update(&mut native, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

fn key(native: &mut VisualTestContext, down: bool, is_held: bool) {
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    if down {
        native.simulate_event(gpui_kit::KeyDownEvent {
            keystroke,
            is_held,
            prefer_character_input: false,
        });
    } else {
        native.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    }
    native.update(draw);
}

fn second_click(native: &mut VisualTestContext, at: gpui_kit::Point<Pixels>) {
    let (button, modifiers) = (gpui_kit::MouseButton::Left, gpui_kit::Modifiers::none());
    native.simulate_event(gpui_kit::MouseDownEvent {
        button,
        position: at,
        modifiers,
        click_count: 2,
        first_mouse: false,
    });
    native.simulate_event(gpui_kit::MouseUpEvent {
        button,
        position: at,
        modifiers,
        click_count: 2,
    });
    native.update(draw);
}

/// Enter held down since before the card opened (pressed on the desk, the
/// card opening under it and taking the keys, the key repeating, released
/// on the card) does not approve it: that press did not begin on the card.
/// A whole press on Approve after it opened does.
#[gpui_kit::test]
fn enter_held_from_before_the_card_opened_does_not_approve_it(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    native.update(draw);
    key(&mut native, true, false);
    let mut told = ask(&view, &mut native, "chat", "chat asks to suspend agent #3.");
    native.update(|window, cx| {
        assert_eq!(
            focused_node(window, cx),
            Some((Role::Dialog, "chat asks to suspend agent #3.".to_owned())),
            "the card took the keys"
        );
    });
    for _ in 0..3 {
        key(&mut native, true, true);
    }
    key(&mut native, false, false);
    assert!(consent::front().is_some(), "a held key answered the card");
    assert!(shows(&mut native, "chat asks to suspend agent #3."));
    key(&mut native, true, false);
    key(&mut native, false, false);
    assert!(
        consent::front().is_some(),
        "an Enter on the card itself answered it"
    );
    to_approve(&mut native);
    key(&mut native, true, false);
    key(&mut native, false, false);
    assert!(approved(&mut told), "an Enter on Approve approves it");
}

#[gpui_kit::test]
fn approve_takes_no_click_that_carries_on_a_count_or_enter_on_the_card(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let said = "Program chat asks your key to vote in the validators' program.";
    let mut told = consent::queue("chat", 0, saying(said)).expect("queued");
    sync(&view, &mut native);
    assert!(shows(&mut native, said));
    let at = comes_to_approve(&mut native);
    let none = gpui_kit::Modifiers::none();
    second_click(&mut native, at);
    key(&mut native, true, false);
    key(&mut native, false, false);
    assert!(
        consent::front().is_some(),
        "a second click of a count, or an Enter on the card, approved it"
    );
    native.simulate_click(at, none);
    assert!(approved(&mut told), "a click of its own approves it");
}

#[gpui_kit::test]
fn approve_stays_on_screen_under_a_long_description(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    native.simulate_resize(size(px(1280.), px(400.)));
    super::activate(&mut native);
    let field = |n: usize| consent::Fact {
        label: Words::as_is(format!("field{n}")),
        value: Words::as_is("x".repeat(150)),
        mono: false,
    };
    let words = InEach::made(|_| consent::Card {
        head: Words::as_is("chat asks to change your account"),
        facts: (0..6).map(field).collect(),
        verb: Words::as_is("Approve"),
        ..Default::default()
    });
    let _told = consent::queue("chat", 0, words).expect("queued");
    sync(&view, &mut native);
    let at = bar_button(&mut native, "consent-approve");
    assert!(at.y < px(400. - 22.), "Approve below the window: {at:?}");
}

fn colour_where_the_cards_scrollbar_rests(native: &mut VisualTestContext) -> gpui_kit::Hsla {
    let nodes = native.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    let nodes = nodes.as_array().unwrap().iter();
    let card = { nodes }
        .find(|node| node["role"] == "Dialog")
        .expect("the card");
    let edge = |n: usize| card["bounds"][n].as_f64().unwrap() as f32;
    let (right, top) = (edge(2), edge(1));
    let at = gpui_kit::point(px(right - 8.), px(top + 16.));
    native.update(|window, _| ground_at(window, at.scale(window.scale_factor())).1)
}

fn ground_at(
    window: &Window,
    at: gpui_kit::Point<gpui_kit::ScaledPixels>,
) -> (gpui_kit::Bounds<gpui_kit::ScaledPixels>, gpui_kit::Hsla) {
    let quads = window.painted_quads();
    quads
        .iter()
        .rev()
        .find_map(|quad| {
            let seen = quad.bounds.intersect(&quad.content_mask.bounds);
            let colour = quad.background.as_solid()?;
            (seen.contains(&at) & (colour.a > 0.)).then_some((seen, colour))
        })
        .expect("the card's ground")
}

#[gpui_kit::test]
fn words_longer_than_the_window_leaves_room_for_show_a_scrollbar(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let words = InEach::made(|_| consent::Card {
        head: Words::as_is("Let Huddle use your microphone?"),
        body: Words::as_is("Allow it once and it can use the microphone. ".repeat(12)),
        verb: Words::as_is("Allow"),
        ..Default::default()
    });
    let _told = consent::queue("huddle", 0, words).expect("queued");
    sync(&view, &mut native);
    let ground = colour_where_the_cards_scrollbar_rests(&mut native);

    native.simulate_resize(size(px(1280.), px(240.)));
    sync(&view, &mut native);
    let edge = colour_where_the_cards_scrollbar_rests(&mut native);
    assert_ne!(edge, ground, "nothing shows that the words go on");
}

#[gpui_kit::test]
fn a_click_begun_before_the_card_opened_does_not_approve_it(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let told = ask(&view, &mut native, "chat", "chat asks to suspend agent #3.");
    let at = bar_button(&mut native, "consent-approve");
    drop(told);
    sync(&view, &mut native);
    assert!(!shows(&mut native, "chat asks to suspend agent #3."));
    let none = gpui_kit::Modifiers::none();
    native.simulate_mouse_down(at, gpui_kit::MouseButton::Left, none);
    native.update(draw);
    let mut told = ask(&view, &mut native, "chat", "chat asks to revoke agent #4.");
    native.simulate_mouse_up(at, gpui_kit::MouseButton::Left, none);
    native.update(draw);
    assert!(
        consent::front().is_some(),
        "a press from before answered it"
    );
    let at = comes_to_approve(&mut native);
    native.simulate_click(at, none);
    assert!(approved(&mut told), "a click on the card approves it");
}

#[gpui_kit::test]
fn a_withdrawn_asks_card_gives_way_to_a_new_card(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let (first, second, third) = (
        "chat asks to suspend agent #3.",
        "forge asks to revoke agent #4.",
        "members asks to suspend agent #5.",
    );
    let told = ask(&view, &mut native, "chat", first);
    let second_told = ask(&view, &mut native, "forge", second);
    let mut third_told = ask(&view, &mut native, "members", third);
    assert!(shows(&mut native, first));
    let at = bar_button(&mut native, "consent-approve");
    let none = gpui_kit::Modifiers::none();

    native.simulate_mouse_down(at, gpui_kit::MouseButton::Left, none);
    native.update(draw);
    drop(told);
    sync(&view, &mut native);
    assert!(shows(&mut native, second), "the next ask's card");
    assert!(!shows(&mut native, first));
    native.simulate_mouse_up(at, gpui_kit::MouseButton::Left, none);
    native.update(draw);
    assert!(
        fronts(second),
        "a click begun on the old card answered the new one"
    );

    to_approve(&mut native);
    key(&mut native, true, false);
    drop(second_told);
    sync(&view, &mut native);
    assert!(shows(&mut native, third), "the next ask's card");
    key(&mut native, false, false);
    assert!(
        fronts(third),
        "an Enter begun on the old card answered the new one"
    );
    key(&mut native, true, false);
    key(&mut native, false, false);
    assert!(
        fronts(third),
        "the keys went from one card's Approve to the next one's"
    );

    let at = comes_to_approve(&mut native);
    native.simulate_click(at, none);
    assert!(approved(&mut third_told), "a click on the card approves it");
}

#[gpui_kit::test]
fn a_question_that_comes_up_under_a_press_is_not_answered_by_it(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let mut first = ask(&view, &mut native, "chat", "chat asks to suspend agent #3.");
    let mut next = ask(
        &view,
        &mut native,
        "forge",
        "forge asks to revoke agent #4.",
    );
    let at = comes_to_approve(&mut native);
    let mut pressed = |told: &mut consent::Told| {
        native.update(draw);
        native.simulate_click(at, gpui_kit::Modifiers::none());
        native.run_until_parked();
        answered(told)
    };
    assert_eq!(pressed(&mut first), Some(true));
    for nth in 1..4 {
        assert_eq!(pressed(&mut next), None, "press {nth} was for the first");
    }

    drop(next);
    sync(&view, &mut native);
    let mut under = ask(&view, &mut native, "chat", "chat asks to suspend agent #3.");
    let mut pressed = |native: &mut VisualTestContext| {
        native.update(draw);
        native.simulate_click(at, gpui_kit::Modifiers::none());
        native.run_until_parked();
        answered(&mut under)
    };
    assert_eq!(pressed(&mut native), None, "drawn where the pointer rests");
    comes_to_approve(&mut native);
    assert_eq!(
        pressed(&mut native),
        Some(true),
        "once the person came to it"
    );
}

#[gpui_kit::test]
fn a_dangerous_verb_keeps_its_colour_when_it_comes_up_under_a_finger(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let ask = |native: &mut VisualTestContext| {
        let words = InEach::made(|_| consent::Card {
            head: Words::as_is("Revoke this agent?"),
            verb: Words::as_is("Confirm"),
            danger: true,
            ..Default::default()
        });
        let told = consent::queue("chat", 0, words).expect("queued");
        sync(&view, native);
        told
    };
    let first = ask(&mut native);
    let at = bar_button(&mut native, "consent-approve");
    let middle = native.update(|window, _| at.scale(window.scale_factor()));
    let (button, danger) = native.update(|window, _| ground_at(window, middle));
    let edge = gpui_kit::point(middle.x, button.top());
    drop(first);
    sync(&view, &mut native);
    taps(at, &mut native);
    let mut told = ask(&mut native);
    native.update(|window, _| {
        assert_ne!(ground_at(window, middle).1, danger, "not filled yet");
        assert_eq!(ground_at(window, edge).1, danger, "the red outline");
    });
    taps(at, &mut native);
    assert_eq!(answered(&mut told), None);
    taps(at, &mut native);
    assert_eq!(answered(&mut told), Some(true));
}

#[gpui_kit::test]
fn a_finger_answers_a_question_under_it_with_its_next_tap(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let said = "chat asks to suspend agent #3.";
    let told = ask(&view, &mut native, "chat", said);
    let at = bar_button(&mut native, "consent-approve");
    drop(told);
    sync(&view, &mut native);
    taps(at, &mut native);

    let mut told = ask(&view, &mut native, "chat", said);
    native.update(draw);
    taps(at, &mut native);
    assert_eq!(answered(&mut told), None, "it went on tapping there");
    taps(at, &mut native);
    assert_eq!(answered(&mut told), Some(true));

    taps(gpui_kit::point(px(1.), px(1.)), &mut native);
    let mut told = ask(&view, &mut native, "chat", said);
    native.update(draw);
    taps(at, &mut native);
    assert_eq!(answered(&mut told), Some(true), "it came from elsewhere");
}

#[gpui_kit::test]
fn a_reader_answers_a_question_once_it_is_in_sight(cx: &mut TestAppContext) {
    let (view, mut native) = open(seeds::desk(), cx);
    let app = super::super::layers::tests::entities(&view, &mut native);
    super::activate(&mut native);
    let mut told = ask(&view, &mut native, "chat", "chat asks to suspend agent #3.");
    read_and_pressed("Approve", &mut native);
    assert_eq!(answered(&mut told), Some(true), "a reader has no pointer");

    let _call = popped_out("consent-read", &view, &mut native);
    let mut told = ask(&view, &mut native, "chat", "chat asks to revoke agent #4.");
    read_and_pressed("Approve", &mut native);
    assert_eq!(answered(&mut told), None, "it lies under the call");
    let (front, console) = app
        .windows
        .read_with(&native, |windows, _| (windows.front(), windows.console()));
    assert_eq!(front, console, "it was not brought in sight");
    native.update(draw);
    read_and_pressed("Approve", &mut native);
    assert_eq!(answered(&mut told), Some(true));
}

/// scout stops for good, as identity says it and `chat` asks it.
fn stops() -> InEach<consent::Card> {
    use describe::{Value, say};
    let signing = consent::Signing {
        program: "chat".into(),
        formerly: Vec::new(),
        offices: None,
        target: "identity".into(),
        body: vec![1],
        own: Some(7),
    };
    let scout = || Value::Account(12);
    let takes = consent::Takes::Away(describe::Description::warning([
        (
            "en",
            vec![
                say![scout(), " stops for good"],
                say!["Nothing brings it back."],
            ],
        ),
        (
            "ko",
            vec![
                say![scout(), " 계정을 영구 정지할까요?"],
                say!["계정의 키가 모두 삭제됩니다. 영구 정지는 취소할 수 없습니다."],
            ],
        ),
    ]));
    let read = consent::Read {
        words: Vec::new(),
        description: None,
        filled: Vec::new(),
        takes,
        by: ducktape_host::backend::guard::By::TheSeat,
        account: Default::default(),
    };
    let names = consent::Names {
        accounts: [(7, "ada".into()), (12, "scout".into())].into(),
        ..Default::default()
    };
    signing.words(None, &read, &names)
}

const STOPS: [&str; 8] = [
    "scout stops for good",
    "Nothing brings it back.",
    "In the words of identity",
    "Asked by: chat",
    "Account: ada",
    "Exact values",
    "Cancel",
    "Confirm",
];

/// The dialog and the phone's sheet say the same words in the same order, open the exact values at a press, and change
/// language with the app while they are up.
#[gpui_kit::test]
fn a_card_says_the_same_on_every_device_and_in_the_apps_language(cx: &mut TestAppContext) {
    for touch in [false, true] {
        ducktape_host::contract::testing::touch_first_for_test(touch);
        let (view, mut native) = open(seeds::desk(), cx);
        super::activate(&mut native);
        native.update(|_, cx| ducktape_host::locale::choose(Some("en"), cx));
        let told = consent::queue("chat", 0, stops()).expect("queued");
        sync(&view, &mut native);
        let nodes = native.update(|window, cx| {
            draw(window, cx);
            crate::shell::layers::tests::natives("shell", window, cx)
        });
        let mut on_card: Vec<(i64, i64, &str)> = (nodes.as_array().unwrap().iter())
            .filter(|node| node["role"] != "Dialog")
            .filter(|node| node["id"].as_str().unwrap().starts_with("shell:consent-"))
            .map(|node| {
                let at = |n: usize| node["bounds"][n].as_i64().unwrap();
                (at(1), at(0), node["name"].as_str().unwrap())
            })
            .filter(|(_, _, name)| !name.is_empty())
            .collect();
        on_card.sort_unstable();
        let read: Vec<&str> = on_card.into_iter().map(|(_, _, name)| name).collect();
        assert_eq!(read, STOPS, "touch {touch}");
        let folded = bar_button(&mut native, "consent-exact");
        native.simulate_click(folded, gpui_kit::Modifiers::none());
        native.run_until_parked();
        let opens = shows(&mut native, "Sent to: identity");
        assert!(opens, "touch {touch}: a press opens the exact values");
        assert!(consent::front().is_some(), "and answers nothing");
        let expanded = bar_button(&mut native, "consent-exact");
        native.simulate_click(expanded, gpui_kit::Modifiers::none());
        native.run_until_parked();
        native.update(|_, cx| ducktape_host::locale::choose(Some("ko"), cx));
        native.run_until_parked();
        for said in [
            "scout 계정을 영구 정지할까요?",
            "identity에서 제공한 설명",
            "요청한 앱: chat",
            "요청 상세 정보",
            "확인",
        ] {
            assert!(shows(&mut native, said), "touch {touch}: {said}");
        }
        assert!(!shows(&mut native, "요청 대상: identity"));
        let folded = bar_button(&mut native, "consent-exact");
        native.simulate_click(folded, gpui_kit::Modifiers::none());
        native.run_until_parked();
        assert!(shows(&mut native, "요청 대상: identity"));
        assert!(consent::front().is_some(), "and answers nothing");
        drop(told);
        sync(&view, &mut native);
    }
}

/// Under touch the card is a sheet docked to the window's bottom. A second click of a count is no yes, as on the
/// desktop; Cancel refuses it.
#[gpui_kit::test]
fn under_touch_the_card_is_a_sheet_at_the_foot(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (view, mut native) = open(seeds::desk(), cx);
    super::activate(&mut native);
    let mut told = consent::queue("chat", 0, stops()).expect("queued");
    sync(&view, &mut native);
    let nodes = native.update(|window, cx| {
        draw(window, cx);
        crate::shell::layers::tests::natives("shell", window, cx)
    });
    let card = find(&nodes, "Dialog", STOPS[0]);
    let high = native.update(|window, _| f32::from(window.viewport_size().height));
    assert_eq!(
        card["bounds"][3].as_f64().unwrap() as f32,
        high,
        "docked to the bottom: {}",
        card["bounds"]
    );
    let none = gpui_kit::Modifiers::none();
    let at = bar_button(&mut native, "consent-approve");
    second_click(&mut native, at);
    assert!(
        consent::front().is_some(),
        "a second click of a count approved it"
    );
    let at = bar_button(&mut native, "consent-cancel");
    native.simulate_click(at, none);
    assert!(consent::front().is_none(), "Cancel answered it");
    assert!(!approved(&mut told), "and refused it");
}

#[gpui_kit::test]
fn the_result_the_arrows_pick_is_in_sight(cx: &mut TestAppContext) {
    use crate::shell::layers::tests::is_in_sight;
    let programs: Vec<&'static str> = (0..30).map(|nth| &*format!("found-{nth}").leak()).collect();
    let mut seed = seeds::desk();
    seed.session.chain = "found".into();
    let (view, mut native) = open(seed, cx);
    super::activate(&mut native);
    let app = entities(&view, &mut native);
    for &program in &programs {
        crate::runtime::seat_compiled_for_test(&app.net.network, program, program, "");
    }
    let roster = crate::runtime::Roster::listing(&programs);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    show(&view, &mut native, Some(Overlay::Spotlight));
    native.run_until_parked();
    native.update(draw);
    let down = (1..25).map(|nth| ("down", nth));
    let up = (5..24).rev().map(|nth| ("up", nth));
    for (key, nth) in down.chain(up) {
        native.simulate_keystrokes(key);
        for _ in 0..2 {
            native.run_until_parked();
            native.update(draw);
        }
        assert!(
            is_in_sight(&format!("spotlight/{nth}"), &mut native),
            "{key} to {nth}"
        );
    }
}

#[gpui_kit::test]
fn an_agent_is_asked_from_spotlight_only_while_a_network_takes_questions(cx: &mut TestAppContext) {
    let mut seed = seeds::desk();
    seed.roster = Default::default();
    seed.session.chain = "asks".into();
    let (view, mut native) = open(seed, cx);
    let app = entities(&view, &mut native);
    super::activate(&mut native);
    let notifier = crate::runtime::slot::errands::Notifier::listening("asks", SlotAskable::Nobody);
    let says = |askable: SlotAskable, native: &mut VisualTestContext| {
        notifier.says(askable);
        native.run_until_parked();
        native.update(draw);
    };
    let press = |keys: &str, native: &mut VisualTestContext| {
        native.simulate_keystrokes(keys);
        native.run_until_parked();
        native.update(draw);
    };
    let chip = "Agent: Choose agent";
    press("secondary-e", &mut native);
    assert_eq!(open_now(&view, &mut native), None);
    show(&view, &mut native, Some(Overlay::Spotlight));
    assert!(!shows(&mut native, "Ask mode"), "no network answers an ask");
    press("tab", &mut native);
    assert!(!shows(&mut native, chip), "Tab offered an ask");
    show(&view, &mut native, None);

    says(SlotAskable::These(Vec::new()), &mut native);
    press("secondary-e", &mut native);
    assert_eq!(open_now(&view, &mut native), Some(Overlay::Spotlight));
    let asks = |native: &mut VisualTestContext| {
        let nodes = native.update(draw);
        let nodes = nodes.as_array().unwrap().iter();
        let mut named = nodes.filter(|node| node["name"] == "Ask mode");
        named.any(|node| node["role"] == "Button")
    };
    assert!(asks(&mut native));
    assert!(shows(&mut native, chip));
    press("tab", &mut native);
    assert!(!shows(&mut native, chip), "Tab goes back to Search");
    let said = |native: &mut VisualTestContext| super::told::spoken(native).map(|(_, said)| said);
    assert_eq!(said(&mut native).as_deref(), Some("Search mode"));
    press("tab", &mut native);
    assert!(shows(&mut native, chip));
    assert_eq!(said(&mut native).as_deref(), Some("Ask mode"));

    native.simulate_input("plan");
    press("down", &mut native);
    let spotlight = app
        .windows
        .read_with(&native, |windows, _| windows.spotlight().clone());
    let now = |native: &VisualTestContext| {
        spotlight.read_with(native, |spotlight, _| spotlight.get().clone())
    };
    assert!(now(&native).choosing, "the agents are up");
    press("escape", &mut native);
    assert!(!now(&native).choosing, "Escape puts the agents away");
    assert_eq!(open_now(&view, &mut native), Some(Overlay::Spotlight));
    press("down", &mut native);
    assert!(now(&native).choosing);
    assert_eq!(now(&native).looks_for(), "", "an ask is no search");
    says(SlotAskable::Nobody, &mut native);
    assert!(!asks(&mut native));
    assert!(
        !shows(&mut native, chip),
        "Search is back once nobody can be asked"
    );
    assert_eq!(now(&native).query, "plan");
    assert_eq!(
        now(&native).looks_for(),
        "plan",
        "what was typed is searched"
    );
    press("escape", &mut native);
    assert_eq!(open_now(&view, &mut native), None, "one Escape closes it");
}

/// The first letter of a Korean word puts the agents away as a Latin one does, so the Enter that ends
/// its syllable asks. The syllable's end is no letter: agents brought up over it stay for that Enter.
#[gpui_kit::test]
fn a_syllable_being_composed_is_typed_in_spotlight(cx: &mut TestAppContext) {
    let mut seed = seeds::desk();
    seed.roster = Default::default();
    seed.session.chain = "composes".into();
    let (view, mut native) = open(seed, cx);
    let app = entities(&view, &mut native);
    super::activate(&mut native);
    let notifier =
        crate::runtime::slot::errands::Notifier::listening("composes", SlotAskable::Nobody);
    notifier.says(SlotAskable::These(Vec::new()));
    native.run_until_parked();
    native.update(draw);
    let spotlight = app
        .windows
        .read_with(&native, |windows, _| windows.spotlight().clone());
    let now = |native: &VisualTestContext| {
        spotlight.read_with(native, |spotlight, _| spotlight.get().clone())
    };
    let press = |keys: &str, native: &mut VisualTestContext| {
        native.simulate_keystrokes(keys);
        native.run_until_parked();
        native.update(draw);
    };
    let writes = |syllable: &str, is_done: bool, native: &mut VisualTestContext| {
        let written = native.with_input_handler(|field| match is_done {
            true => field.replace_text_in_range(None, syllable),
            false => field.replace_and_mark_text_in_range(None, syllable, None),
        });
        written.expect("the field has the keys");
        native.run_until_parked();
        native.update(draw);
    };

    press("secondary-e", &mut native);
    press("down", &mut native);
    assert!(now(&native).choosing, "the agents are up");
    writes("ㅎ", false, &mut native);
    assert!(!now(&native).choosing, "a letter puts them away");
    assert_eq!(now(&native).query, "ㅎ");
    writes("한", false, &mut native);
    spotlight.update(&mut native, |spotlight, cx| spotlight.choose(true, cx));
    writes("한", true, &mut native);
    assert!(now(&native).choosing, "the syllable's end is no letter");
    assert_eq!(now(&native).query, "한");

    press("escape", &mut native);
    press("tab", &mut native);
    assert_eq!(now(&native).looks_for(), "한");
    writes("글", false, &mut native);
    assert_eq!(now(&native).looks_for(), "한글", "searched as it shows");
}
