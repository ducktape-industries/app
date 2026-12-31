//! Where the network in hand is, as the card under its name says it, and "Add a device", which brings another there.
use super::sidebar::sidebar;
use super::*;
use crate::shell::layers::tests::{edges, open_console, open_now, press, show};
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

#[gpui_kit::test]
fn the_networks_name_opens_what_leads_there_and_adds_a_device_from_there(cx: &mut TestAppContext) {
    let (view, mut native) = open(on_the_web(sidebar(&[], &[])), cx);
    native.update(draw);
    press("Network: testkit", &mut native);
    assert_eq!(
        open_now(&view, &mut native),
        Some(Overlay::Menu(Popover::LeadsIn))
    );
    let nodes = native.update(draw);
    find(&nodes, "Label", "Web address");
    find(&nodes, "Image", CODE);
    press("Add a device…", &mut native);
    assert_eq!(open_now(&view, &mut native), Some(Overlay::Approve));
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
fn a_network_nothing_leads_to_says_so_and_what_works_instead(cx: &mut TestAppContext) {
    let name = Overlay::Menu(Popover::LeadsIn);
    let mut seed = at_home(sidebar(&[], &[]));
    seed.known.networks[0].by_link.every_app_finds = Some(false);
    let (view, mut native) = open((seed, name), cx);
    let nodes = native.update(draw);
    find(&nodes, "Label", "testkit has no link yet");
    find(&nodes, "Button", "Add a device…");
    assert!(!holds(&nodes, "Image", CODE), "a code of nothing");
    show(&view, Some(Overlay::Approve), &mut native);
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
fn until_the_network_said_what_leads_there_nothing_says_that_none_does(cx: &mut TestAppContext) {
    let name = Overlay::Menu(Popover::LeadsIn);
    let (_view, mut native) = open((at_home(sidebar(&[], &[])), name), cx);
    let nodes = native.update(draw);
    find(&nodes, "Label", "The link to testkit isn't known here yet");
    find(&nodes, "Button", "Add a device…");
    assert!(!holds(&nodes, "Label", "testkit has no link yet"));
}

#[gpui_kit::test]
fn under_a_bar_the_tile_of_the_network_in_use_opens_what_leads_there(cx: &mut TestAppContext) {
    let seed = on_the_web(seeds::desk()).drawn_as(DrawnLayout::Bar);
    let (view, mut native) = open(seed, cx);
    native.update(draw);
    press("testkit, current network", &mut native);
    let card = Overlay::Menu(Popover::LeadsIn);
    assert_eq!(open_now(&view, &mut native), Some(card));
    let nodes = native.update(draw);
    find(&nodes, "Image", CODE);
    let [x0, y0, ..] = edges(&mut native, "leads-in").map(|at| at as f32);
    let [_, top, right, bottom] = bounds(&nodes, &format!("shell:network-rail/{ON_THE_WEB}"));
    assert!(
        x0 >= right && (top - 1. ..bottom).contains(&y0),
        "beside its tile: {x0},{y0} by {right},{top}..{bottom}"
    );
    press("testkit, current network", &mut native);
    assert_eq!(open_now(&view, &mut native), None);
}

#[gpui_kit::test]
fn the_menu_of_networks_says_where_the_one_in_hand_is(cx: &mut TestAppContext) {
    let nodes = networks_in_their_own_window(on_the_web(seeds::desk()), cx).update(draw);
    find(&nodes, "Dialog", "Networks");
    find(&nodes, "Image", CODE);
    find(&nodes, "Menu", "Networks");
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
