//! The network's page from each layout, and what brings another device to it.
use super::sidebar::sidebar;
use super::*;
use crate::shell::layers::tests::{open_console, open_now, press, show};
use ducktape_host::session::{Approving, KnownState};

const ON_THE_WEB: &str = "https://garage.example.org";
const AT_HOME: &str = "http://127.0.0.1:1";
const CODE: &str = "QR code of the link";

/// `seed` on a network whose web address leads any device to it.
fn on_the_web(seed: Seed) -> Seed {
    known_at(ON_THE_WEB, seed)
}

/// `seed` on a network whose one address opens on this computer alone.
fn at_home(seed: Seed) -> Seed {
    known_at(AT_HOME, seed)
}

fn known_at(url: &str, mut seed: Seed) -> Seed {
    seed.session.connected_rpc = url.into();
    seed.known = KnownState::reached(vec![crate::backend::RecentEndpoint {
        url: url.into(),
        network: "testkit".into(),
        founded: 1,
        ..Default::default()
    }]);
    seed
}

fn holds(nodes: &serde_json::Value, role: &str, name: &str) -> bool {
    let nodes = nodes.as_array().unwrap();
    (nodes.iter()).any(|node| node["role"] == role && node["name"] == name)
}

const PROGRAM: &str = "our-network";

fn with_page(app: &Entities, native: &mut VisualTestContext) {
    let menus = r#"[{"menu":"network","route":"ours","icon":"icons/bot.svg","name":"About us"}]"#;
    let says = [
        ("name", "Operations"),
        ("group", "Monitor"),
        ("menus", menus),
    ];
    crate::runtime::seat_saying_for_test(&app.net.network, PROGRAM, &says);
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(native, |rail, cx| rail.read_off(roster, cx));
    native.run_until_parked();
    native.update(draw);
}

fn opened_its_page(app: &Entities, cx: &TestAppContext) {
    let instance = app.windows.read_with(cx, |windows, cx| {
        windows.by_window().values().find_map(|own| {
            let layout = own.desk.read(cx).get();
            let pane = layout
                .panes
                .iter()
                .find(|pane| pane.program() == Some(PROGRAM))?;
            Some(pane.instance)
        })
    });
    let instance = instance.expect("the network's page did not open");
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, instance).as_deref(),
        Some("ours")
    );
}

#[gpui_kit::test]
fn name_tile_and_switcher_open_the_networks_own_page(cx: &mut TestAppContext) {
    let cases = [
        (sidebar(&[], &[]), "Workspace: testkit"),
        (
            seeds::desk().drawn_as(DrawnLayout::Bar),
            "testkit, current workspace",
        ),
    ];
    for (seed, button) in cases {
        let (app, _, _, mut native) = open_console(on_the_web(seed), cx);
        activate(&mut native);
        with_page(&app, &mut native);
        press(button, &mut native);
        native.run_until_parked();
        opened_its_page(&app, &native);
    }
    let (app, mut menu) = networks_in_their_own_window(on_the_web(seeds::desk()), cx);
    with_page(&app, &mut menu);
    let nodes = menu.update(draw);
    find(&nodes, "Menu", "Workspaces");
    assert!(!holds(&nodes, "Image", CODE));
    crate::shell::halo_log::tests::click(&mut menu, "testkit (current)");
    opened_its_page(&app, &menu);
}

#[gpui_kit::test]
fn without_a_network_page_the_name_opens_the_networks_list(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::{TestHost, host_for_test};
    let (view, mut native) = open(at_home(sidebar(&[], &[])), cx);
    host_for_test(TestHost::OverCurrent);
    activate(&mut native);
    press("Workspace: testkit", &mut native);
    assert_eq!(
        open_now(&view, &mut native),
        Some(Overlay::Settings(SettingsPage::Networks))
    );
}

#[gpui_kit::test]
fn adding_a_device_shows_the_address_it_can_open(cx: &mut TestAppContext) {
    let (_, mut native) = open((on_the_web(sidebar(&[], &[])), Overlay::Approve), cx);
    let nodes = native.update(draw);
    find(&nodes, "Image", CODE);
    find(&nodes, "TextInput", "Code");
    find(
        &nodes,
        "Label",
        "Phone: point the camera at this, or scan it in Ducktape. Computer: open the address in a browser or in \
         Ducktape. There, choose to add it from another device.",
    );
}

#[gpui_kit::test]
fn only_an_address_another_device_can_reach_stands_on_add_a_device(cx: &mut TestAppContext) {
    let (_, mut native) = open((at_home(sidebar(&[], &[])), Overlay::Approve), cx);
    let nodes = native.update(draw);
    find(
        &nodes,
        "Label",
        "On the new device, open an invite to testkit. Choose there to add it from another device instead of making an \
         account, and type the code it shows here.",
    );
    find(&nodes, "TextInput", "Code");
    assert!(
        !holds(&nodes, "Image", CODE),
        "an address that opens on this computer alone was shown to another"
    );
}

#[gpui_kit::test]
fn the_one_device_of_an_account_says_so_within_the_dialog(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = open_console(on_the_web(seeds::desk()), cx);
    native.update(|_, cx| {
        (app.account).update(cx, |account, cx| account.seed_the_one_device(cx));
    });
    show(&view, Some(Overlay::Approve), &mut native);
    let nodes = native.update(draw);
    let right = |of: &serde_json::Value| of["bounds"][2].as_f64().unwrap();
    let card = right(find(&nodes, "Dialog", "Add a device"));
    let note = right(node(&nodes, "shell:approve/only-here"));
    assert!(
        note < card - 20.,
        "its words end at {note} in a card that ends at {card}"
    );
}

#[gpui_kit::test]
fn a_device_that_came_in_is_said_until_the_dialog_is_closed(cx: &mut TestAppContext) {
    let seed = on_the_web(seeds::desk());
    let (app, _, view, mut native) = open_console(seed, cx);
    show(&view, Some(Overlay::Approve), &mut native);
    native.update(|_, cx| {
        app.account.update(cx, |account, cx| {
            let mut state = account.get().clone();
            state.approve = Approving::Added;
            account.seed(state, None, None, cx);
        })
    });
    let nodes = native.update(draw);
    find(&nodes, "Label", "The new device was added");
    press("Done", &mut native);
    assert_eq!(open_now(&view, &mut native), None);
}
