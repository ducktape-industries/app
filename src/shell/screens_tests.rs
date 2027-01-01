//! The shell's own screens as the inspector reads them (`ax::natives`): a
//! native input reports its current text as its value (a password's none),
//! and a test presses and types into the controls by their ids.
use super::*;
use ducktape_host::locale::Phrase;

macro_rules! each {
    ($check:ident: $($name:ident => $case:expr),+ $(,)?) => {$(
        #[gpui_kit::test]
        fn $name(cx: &mut TestAppContext) {
            $check($case, cx);
        }
    )+};
}

mod intro;
mod korean;
mod launcher;
mod leads_in;
mod overlays;
pub(in crate::shell) mod roving;
mod seeds;
mod sidebar;
mod title_bar;
pub(in crate::shell) mod told;
use super::entities::{Account, AccountStep, Entities, Overlay, Popover, Screen, SettingsPage};
use super::layers::tests::{Seed, entities, set_screen};
use super::layouts::DrawnLayout;
use ducktape_host::backend::{Retype, Typed};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, Window, px, size};

fn draw(window: &mut Window, cx: &mut gpui_kit::App) -> serde_json::Value {
    ducktape_host::render::draw_frame(window, cx);
    window.simulate_next_frame(cx);
    ducktape_host::render::draw_frame(window, cx);
    super::layers::tests::natives("shell", window, cx)
}

fn type_into(field: &str, text: &str, window: &mut Window, cx: &mut gpui_kit::App) {
    draw(window, cx);
    let target = super::layers::tests::native(None, field, window, cx);
    ducktape_host::ax::natives::type_into(&target, text, window, cx)
        .unwrap_or_else(|(_, why)| panic!("{why}"));
}

fn activate(native: &mut VisualTestContext) {
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    native.update(|window, _| assert!(window.is_window_active(), "the window did not activate"));
}

fn node<'a>(nodes: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == id)
        .unwrap_or_else(|| panic!("no {id} in {nodes}"))
}

fn bounds(nodes: &serde_json::Value, id: &str) -> [f32; 4] {
    let at = |n: usize| node(nodes, id)["bounds"][n].as_f64().unwrap() as f32;
    [at(0), at(1), at(2), at(3)]
}

fn middle(nodes: &serde_json::Value, id: &str) -> gpui_kit::Point<gpui_kit::Pixels> {
    let [x0, y0, x1, y1] = bounds(nodes, id);
    gpui_kit::point(px((x0 + x1) / 2.), px((y0 + y1) / 2.))
}

fn press(within: &str, id: &str, window: &mut Window, cx: &mut gpui_kit::App) {
    draw(window, cx);
    let target = super::layers::tests::native(Some(within), id, window, cx);
    ducktape_host::ax::natives::press(&target, "click", window, cx)
        .unwrap_or_else(|(_, why)| panic!("{why}"));
}

fn find<'a>(nodes: &'a serde_json::Value, role: &str, name: &str) -> &'a serde_json::Value {
    nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["role"] == role && node["name"] == name)
        .unwrap_or_else(|| panic!("missing {role} {name:?} in {nodes}"))
}

pub(super) struct Scene(Seed, Option<Overlay>);

impl<S: Into<Seed>> From<S> for Scene {
    fn from(seed: S) -> Self {
        Self(seed.into(), None)
    }
}

impl<S: Into<Seed>> From<(S, Overlay)> for Scene {
    fn from((seed, overlay): (S, Overlay)) -> Self {
        Self(seed.into(), Some(overlay))
    }
}

pub(super) fn open(
    scene: impl Into<Scene>,
    cx: &mut TestAppContext,
) -> (Entity<WindowRoot>, VisualTestContext) {
    let Scene(seed, overlay) = scene.into();
    let (_, _, view, mut native) = super::layers::tests::open_console(seed, cx);
    if let Some(overlay) = overlay {
        super::layers::tests::show(&view, Some(overlay), &mut native);
    }
    (view, native)
}

#[gpui_kit::test]
fn the_invite_has_its_own_empty_field_and_gives_back_the_address_form(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.session.endpoint = "127.0.0.1:9000".to_owned();
    let (_view, mut native) = open(seed, cx);
    let nodes = native.update(draw);
    find(&nodes, "Heading", "Welcome to Ducktape");
    let start = bounds(&nodes, "shell:set-up-node");
    let join = bounds(&nodes, "shell:join-invite");
    assert_eq!([start[1], start[3]], [join[1], join[3]]);
    assert!(start[2] < join[0]);
    assert!(join[3] < bounds(&nodes, "shell:endpoint/field")[1]);
    native.update(|window, cx| press("launcher", "join-invite", window, cx));
    let nodes = native.update(draw);
    find(&nodes, "Heading", "Join with an invite");
    let link = find(&nodes, "TextInput", "Invite link");
    assert_eq!(link["keys"], true);
    assert_eq!(link["value"], "");
    native.simulate_keystrokes("enter");
    assert!(
        native
            .update(draw)
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["role"] != "Alert")
    );
    native
        .update(|window, cx| type_into("endpoint/field", "duck://#DNVQBG36DJEMZESZFY", window, cx));
    native.simulate_keystrokes("enter");
    let nodes = native.update(draw);
    find(
        &nodes,
        "Alert",
        "This link was cut short or changed on its way. Copy the whole link, then open it again.",
    );
    native.update(|window, cx| press("launcher", "invite-back", window, cx));
    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "TextInput", "Workspace name, link or address")["value"],
        ""
    );
    assert!(
        nodes
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["role"] != "Alert")
    );
}

#[gpui_kit::test]
fn connect_screen_exposes_the_endpoint_and_names_its_error(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.session.endpoint = "127.0.0.1:9000".to_string();
    seed.session.endpoint_error = Phrase::as_is("no route to host");
    let (_view, mut native) = open(seed, cx);

    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "TextInput", "Workspace name, link or address")["value"],
        "127.0.0.1:9000"
    );
    assert_eq!(
        find(&nodes, "Alert", "no route to host")["name"],
        "no route to host"
    );

    native.update(|window, cx| type_into("endpoint/field", "10.0.0.5:8844", window, cx));
    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "TextInput", "Workspace name, link or address")["value"],
        "10.0.0.5:8844"
    );
}

#[gpui_kit::test]
fn a_console_that_moved_on_before_its_window_stood_draws_the_network_it_moved_to(
    cx: &mut TestAppContext,
) {
    let left = "duck://homenet-7577a484";
    let mut seed = Seed::boot();
    seed.session.endpoint = left.to_string();
    let (_, _, _view, mut native) = super::layers::tests::open_moved_on(seed, cx);

    let nodes = native.update(draw);
    let field = find(&nodes, "TextInput", "Workspace name, link or address");
    assert_ne!(field["value"], left);
}

#[gpui_kit::test]
fn an_old_password_key_reaches_unlock_with_its_button(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    let (view, mut native) = open(seed, cx);
    let entities = entities(&view, &mut native);
    native.update(|_, cx| {
        entities.account.update(cx, |account, cx| {
            account.seat().answer_open(Ok(None));
            account.seat_moved(cx)
        })
    });
    let nodes = native.update(draw);
    find(&nodes, "Button", "Unlock");
    find(&nodes, "PasswordInput", "Password for this device's key");
    assert!(
        !nodes.to_string().contains("Opening this device"),
        "the key screen still waits: {nodes}"
    );
}

#[gpui_kit::test]
fn a_small_window_keeps_the_bars_buttons_and_the_desks(cx: &mut TestAppContext) {
    const LISTED: [&str; 3] = ["gate-a", "gate-b", "gate-c"];
    let bar = ["shell:rail-search", "shell:settings"];
    let desk = ["shell:empty-desk/new", "shell:empty-desk/help"];
    for (lists, wide, kept) in [
        (false, 353., [bar[0], bar[1]]),
        (false, 240., [bar[0], bar[1]]),
        (true, 240., [bar[0], bar[1]]),
        (true, 353., [desk[0], desk[1]]),
    ] {
        let mut seed = seeds::desk();
        if lists {
            seed.roster = crate::runtime::Roster::listing(&LISTED);
        }
        let (_view, mut native) = open(seed, cx);
        native.simulate_resize(size(px(wide), px(400.)));
        native.run_until_parked();
        let mut nodes = native.update(draw);
        for _ in 0..4 {
            nodes = native.update(draw);
        }
        for id in kept {
            let [left, _, right, _] = bounds(&nodes, id);
            assert!(
                left >= 0. && right <= wide,
                "{id} at {wide}: {left}..{right}"
            );
        }
    }
}

#[gpui_kit::test]
fn the_buttons_under_a_launcher_screen_stay_in_a_narrow_window(cx: &mut TestAppContext) {
    const WIDE: f32 = 353.;
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    seed.account.key = ducktape_host::backend::KeySeat::Password;
    let (_view, mut native) = open(seed, cx);
    native.simulate_resize(size(px(WIDE), px(400.)));
    native.run_until_parked();
    let nodes = native.update(draw);
    let unlock = find(&nodes, "Button", "Unlock");
    let right = unlock["bounds"][2].as_f64().unwrap() as f32;
    assert!(right <= WIDE, "{unlock}");
}

fn told_whole(native: &mut VisualTestContext) -> String {
    told::told(native);
    let tree = native.update(|window, _| window.sent_a11y_tree());
    let tree = tree.expect("a tree");
    let words = (tree.nodes.iter()).flat_map(|(_, node)| [node.value(), node.label()]);
    words.flatten().collect::<Vec<_>>().join("\n")
}

#[gpui_kit::test]
fn words_typed_again_are_asked_for_with_no_count_and_say_how_to_type_24(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    activate(&mut native);
    let again = [Retype::OpenMessages, Retype::Move].map(Typed::Again);
    for typed in again.into_iter().chain([Typed::ToApprove]) {
        set_screen(&view, Screen::Recover { typed }, &mut native);
        let said = told_whole(&mut native);
        let other = "If your paper has 24 words, press Type 24 words below.";
        assert!(said.contains(other), "{said}");
        assert!(!said.contains("12 words"), "{said}");
    }
}

#[gpui_kit::test]
fn recovery_words_are_typed_from_the_first_place_and_a_gap_is_said_under_them(
    cx: &mut TestAppContext,
) {
    let (view, mut native) = open(Seed::boot(), cx);
    activate(&mut native);
    set_screen(
        &view,
        Screen::Recover {
            typed: Typed::ToJoin,
        },
        &mut native,
    );
    let nodes = native.update(draw);
    let first = "shell:recovery-word-1/field";
    assert_eq!(node(&nodes, first)["keys"], true, "ready to type into");
    let said = told_whole(&mut native);
    let longer = "If it has 24 words, press Type 24 words below.";
    assert!(said.contains(longer), "{said}");
    assert!(!said.contains("12 words"), "{said}");
    let nodes = native.update(draw);
    native.simulate_click(middle(&nodes, first), gpui_kit::Modifiers::none());
    native.simulate_keystrokes("l e g a l space w i n n e r space");
    let nodes = native.update(draw);
    assert_eq!(node(&nodes, "shell:recovery-word-3/field")["keys"], true);
    let missing = "Type all 12 words.";
    assert!(!nodes.to_string().contains(missing), "{nodes}");
    native.update(|window, cx| press("launcher", "recover-submit", window, cx));
    let nodes = native.update(draw);
    find(&nodes, "Alert", missing);
    native.update(|window, cx| press("launcher", "recover-other-paper", window, cx));
    let nodes = native.update(draw);
    find(&nodes, "TextInput", "Word 24");
    find(&nodes, "Button", "Type 12 words");
    let said = told_whole(&mut native);
    let shorter = "If it has 12 words, press Type 12 words below.";
    assert!(said.contains(shorter), "{said}");
}

#[gpui_kit::test]
fn sign_in_screens_keep_secret_fields_out_of_the_ax_value(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    seed.account.key = ducktape_host::backend::KeySeat::Password;
    seed.account.error = Phrase::as_is("wrong password");
    let (view, mut native) = open(seed, cx);

    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "Alert", "wrong password")["name"],
        "wrong password"
    );

    native.update(|window, cx| type_into("password/field", "hunter2", window, cx));
    let nodes = native.update(draw);
    let password = find(&nodes, "PasswordInput", "Password for this device's key");
    assert!(
        password.get("value").is_none(),
        "password value leaked into the AX tree: {password}"
    );

    let entities = entities(&view, &mut native);
    native.update(|_, cx| {
        entities.account.update(cx, |account, cx| {
            let mut state = account.get().clone();
            state.key = ducktape_host::backend::KeySeat::Open("ab".into());
            account.seed(state, None, None, cx);
        });
    });
    set_screen(
        &view,
        Screen::Recover {
            typed: Typed::ToJoin,
        },
        &mut native,
    );
    native.update(|window, cx| {
        type_into(
            "recovery-word-1/field",
            "abandon abandon abandon",
            window,
            cx,
        )
    });
    let nodes = native.update(draw);
    let third = find(&nodes, "TextInput", "Word 3");
    assert!(
        !third.to_string().contains("abandon"),
        "the inspector reads a recovery word: {third}"
    );
    assert!(
        !nodes.to_string().contains("abandon"),
        "recovery phrase leaked somewhere in the AX tree: {nodes}"
    );

    native.update(|_, cx| {
        entities.account.update(cx, |account, cx| {
            let state = account.get().clone();
            let words = super::entities::Secret::from(String::from("canoe pond forest"));
            account.seed(state, Some(words), None, cx);
        });
    });
    set_screen(&view, Screen::Phrase, &mut native);
    let nodes = native.update(draw);
    let sheet = nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "shell:phrase")
        .unwrap_or_else(|| panic!("no phrase sheet: {nodes}"));
    assert!(
        sheet["name"].as_str().is_some_and(|name| !name.is_empty()),
        "the sheet shows no words: {sheet}"
    );
    assert!(
        !nodes.to_string().contains("canoe"),
        "new recovery phrase leaked into the AX tree: {nodes}"
    );
}

#[gpui_kit::test]
fn the_key_step_asks_nothing_about_accounts_and_the_account_step_does(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    seed.account.network_answers_without_key = true;
    let (view, mut native) = open(seed, cx);
    let nodes = native.update(draw);
    find(&nodes, "Button", "Read without a key");
    let passkeys = nodes
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| {
            node["name"]
                .as_str()
                .is_some_and(|name| name.contains("passkey"))
        })
        .count();
    assert_eq!(passkeys, 0, "the key screen offered a passkey: {nodes}");

    let entities = entities(&view, &mut native);
    ducktape_host::contract::testing::passkeys_for_test(Some(Ok(())));
    native.update(|_, cx| {
        entities.account.update(cx, |account, cx| {
            let mut state = account.get().clone();
            state.key = ducktape_host::backend::KeySeat::Open("ab".into());
            account.seed(state, None, None, cx);
        });
    });
    set_screen(
        &view,
        Screen::Account {
            step: AccountStep::Name,
        },
        &mut native,
    );
    native.update(|window, cx| type_into("create-account-name/field", "duck", window, cx));
    let nodes = native.update(draw);
    assert_eq!(find(&nodes, "TextInput", "Account name")["value"], "duck");
    find(&nodes, "Button", "Create account");
    find(&nodes, "Button", "Add this device from another device");
    find(&nodes, "Button", "Use a passkey");
    find(&nodes, "Button", "Use recovery words");
    find(&nodes, "Button", "Create with a passkey");
    let middle = |role, name| {
        let bounds = &find(&nodes, role, name)["bounds"];
        (bounds[1].as_f64().unwrap() + bounds[3].as_f64().unwrap()) / 2.
    };
    let said = middle("Label", "Or use");
    for way in ["Use a passkey", "Use recovery words"] {
        let pressed = middle("Button", way);
        assert!((said - pressed).abs() < 1., "{way} is off the line it ends");
    }

    native.update(|_, cx| {
        entities.account.update(cx, |account, cx| {
            let mut state = account.get().clone();
            state.passkeys_refused = Some(Phrase::as_is("Not at this address."));
            account.seed(state, None, None, cx);
        });
    });
    let nodes = native.update(draw);
    find(&nodes, "Button", "Create account");
    find(&nodes, "Button", "Add this device from another device");
    find(&nodes, "Button", "Use recovery words");
    let offered = nodes.as_array().unwrap().iter().any(|node| {
        let button = node["role"] == "Button";
        let name = node["name"].as_str().unwrap_or_default();
        button && name.contains("passkey")
    });
    assert!(!offered, "a passkey was offered where none works: {nodes}");
    assert!(
        nodes.to_string().contains("Not at this address."),
        "nothing said why there is no passkey: {nodes}"
    );
    ducktape_host::contract::testing::passkeys_for_test(None);
}

#[gpui_kit::test]
fn recent_endpoint_rows_and_their_forget_buttons_are_tab_reachable(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.known =
        ducktape_host::session::KnownState::reached(vec![crate::backend::RecentEndpoint {
            url: "http://127.0.0.1:9000".to_string(),
            network: "testkit".to_string(),
            ..Default::default()
        }]);
    let (_view, mut native) = open(seed, cx);
    let nodes = native.update(draw);
    native.simulate_click(
        middle(&nodes, "shell:endpoint/field"),
        gpui_kit::Modifiers::none(),
    );
    let mut reached = Vec::new();
    for _ in 0..16 {
        native.simulate_keystrokes("tab");
        let nodes = native.update(draw);
        reached.extend(
            nodes
                .as_array()
                .unwrap()
                .iter()
                .filter(|node| node["keys"] == true)
                .filter_map(|node| node["id"].as_str().map(str::to_owned)),
        );
    }
    for id in [
        "shell:recent/http://127.0.0.1:9000",
        "shell:forget/http://127.0.0.1:9000",
    ] {
        assert!(
            reached.iter().any(|it| it == id),
            "Tab never reaches {id}, so a keyboard alone can never press it: {reached:?}"
        );
    }
}

#[gpui_kit::test]
fn a_recent_networks_name_takes_the_room_its_address_leaves(cx: &mut TestAppContext) {
    let reached = |port: u32, network: &str| crate::backend::RecentEndpoint {
        url: format!("http://127.0.0.1:{port}"),
        network: network.to_owned(),
        ..Default::default()
    };
    let mut seed = Seed::boot();
    seed.known = ducktape_host::session::KnownState::reached(vec![
        reached(9000, "testkit"),
        reached(9001, "seabright-fork-10-76b0b90aa4108da1"),
    ]);
    let (_view, mut native) = open(seed, cx);
    native.update(draw);
    let [short, short_address, long, long_address] = [
        "recent-name/http://127.0.0.1:9000",
        "recent-address/http://127.0.0.1:9000",
        "recent-name/http://127.0.0.1:9001",
        "recent-address/http://127.0.0.1:9001",
    ]
    .map(|part| native.debug_bounds(part).expect(part));
    assert_eq!(short.size.width, px(120.), "short names keep one column");
    assert!(long.size.width > px(120.), "{long:?}");
    assert!(long.right() < long_address.left(), "{long_address:?}");
    assert!(long_address.size.width > px(0.), "{long_address:?}");
    assert_eq!(short_address.right(), long_address.right());
}

#[gpui_kit::test]
fn a_screen_change_that_unmounts_the_focused_control_refocuses_the_window(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    native.update(draw);
    native.simulate_keystrokes("tab tab tab");
    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "TextInput", "Workspace name, link or address")["keys"],
        true,
        "sanity: tab reaches the endpoint field"
    );

    set_screen(&view, Screen::Unlock { awaiting: false }, &mut native);
    native.update(draw);

    native.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("tab").unwrap(), cx)
    });
    let nodes = native.update(draw);
    assert!(
        nodes
            .as_array()
            .unwrap()
            .iter()
            .any(|node| { node["keys"] == true }),
        "Tab after a screen change should reach a control, not be swallowed: {nodes}"
    );
}

#[gpui_kit::test]
fn shift_tab_leaves_a_text_field_and_tab_comes_back(cx: &mut TestAppContext) {
    let (_view, mut native) = open(Seed::boot(), cx);
    native.update(draw);
    let mut press = |keys: &str| {
        native.simulate_keystrokes(keys);
        native.update(|window, cx| {
            let nodes = draw(window, cx);
            let field = &find(&nodes, "TextInput", "Workspace name, link or address")["keys"];
            (window.focused(cx), *field == true)
        })
    };
    let (field, on_field) = press("tab tab tab");
    assert!(on_field, "sanity: tab reaches the endpoint field");
    let (keys, on_field) = press("shift-tab");
    assert!(
        keys.is_some() && keys != field && !on_field,
        "shift-tab stays on the endpoint field: {keys:?} {field:?} {on_field}"
    );
    let (keys, on_field) = press("tab");
    assert!(
        keys == field && on_field,
        "tab comes back to the endpoint field"
    );
}

#[test]
fn initials_take_the_first_letter_of_two_words() {
    use super::screens::initials;
    assert_eq!(initials("Ada Lovelace King"), "AL");
    assert_eq!(initials("ada"), "A");
    assert_eq!(initials("  "), "?");
    assert_eq!(initials("émile zola"), "ÉZ");
    assert_eq!(initials("Dev #7"), "D7");
    assert_eq!(initials("# ?"), "?");
}

#[gpui_kit::test]
fn a_password_the_model_wiped_leaves_the_field_empty(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    seed.account.key = ducktape_host::backend::KeySeat::Password;
    let (view, mut native) = open(seed, cx);
    native.update(|window, cx| type_into("password/field", "hunter22", window, cx));
    native.update(draw);
    let field = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            view.read(cx)
                .launcher()
                .read(cx)
                .fields
                .password
                .state
                .read(cx)
                .value()
                .to_string()
        })
    };
    assert_eq!(field(&mut native), "hunter22");

    let account = entities(&view, &mut native).account.clone();
    for call in [Account::browse_without_key, Account::sign_in] {
        account.update(cx, call);
        native.update(draw);
    }
    assert_eq!(
        field(&mut native),
        "",
        "the field kept a password the model wiped"
    );
}

fn is_named(nodes: &serde_json::Value, name: &str) -> bool {
    let mut nodes = nodes.as_array().expect("the nodes drawn").iter();
    nodes.any(|node| node["name"] == name)
}

fn is_painted(said: &str, native: &mut VisualTestContext) -> bool {
    native.update(|window, _| {
        let mut painted = window.painted_words();
        painted.any(|(words, _)| &**words == said)
    })
}

#[gpui_kit::test]
fn a_network_that_answers_no_stranger_offers_no_reading_and_no_way_past_its_invite(
    cx: &mut TestAppContext,
) {
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    seed.account.uninvited = true;
    let (view, mut native) = open(seed, cx);
    let nodes = native.update(draw);
    assert!(is_named(&nodes, "Workspaces"));
    assert!(!is_named(&nodes, "Read without a key"));

    let its_name = Screen::Account {
        step: AccountStep::Name,
    };
    set_screen(&view, its_name, &mut native);
    let nodes = native.update(draw);
    assert!(is_painted("New people come in by invite", &mut native));
    assert!(is_named(&nodes, "Workspaces"));
    assert!(!is_named(&nodes, "Not now"));
}

#[gpui_kit::test]
fn a_key_handed_over_is_waited_for_no_more(cx: &mut TestAppContext) {
    const WAITS: &str = "Waiting for the system to hand it over";
    const DONE: &str = "The system handed it over";
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    let (view, mut native) = open(seed, cx);
    native.update(draw);
    assert!(is_painted(WAITS, &mut native));
    assert!(!is_painted(DONE, &mut native));

    set_screen(&view, Screen::Unlock { awaiting: true }, &mut native);
    native.update(draw);
    assert!(is_painted(DONE, &mut native));
    assert!(!is_painted(WAITS, &mut native));
}

#[gpui_kit::test]
fn typed_text_reaches_the_entity_on_change_not_on_draw(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    native.update(draw);
    let field = native.update(|_, cx| {
        view.read(cx)
            .launcher()
            .read(cx)
            .fields
            .endpoint
            .state
            .clone()
    });
    let session = entities(&view, &mut native).session.clone();
    let endpoint = |native: &mut VisualTestContext| {
        native.update(|_, cx| session.read(cx).get().endpoint.clone())
    };
    native.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_all("10.0.0.5:8844", window, cx)
        })
    });
    assert_eq!(
        endpoint(&mut native),
        "10.0.0.5:8844",
        "the session waited for a draw"
    );

    native.update(|window, cx| {
        field.update(cx, |field, cx| field.set_value("abcdef", window, cx));
    });
    native.update(draw);
    let shown = native.update(|_, cx| field.read(cx).value().to_string());
    assert_eq!(
        shown, "abcdef",
        "a draw wiped keys the session had not heard"
    );
    assert_eq!(
        endpoint(&mut native),
        "10.0.0.5:8844",
        "a draw sent the field's text"
    );
}

#[gpui_kit::test]
fn the_account_name_goes_only_with_the_account_steps(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.account.key = ducktape_host::backend::KeySeat::Open("ab".into());
    seed.screen = Screen::Account {
        step: AccountStep::Name,
    };
    let (view, mut native) = open(seed, cx);
    native.update(|window, cx| type_into("create-account-name/field", "duck", window, cx));
    let account = entities(&view, &mut native).account.clone();
    let name = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let field = &view.read(cx).launcher().read(cx).fields.name;
            field.state.read(cx).value().to_string()
        })
    };
    for call in [Account::recover_show, Account::recover_cancel] {
        account.update(cx, call);
        native.update(draw);
    }
    assert_eq!(name(&mut native), "duck", "the field lost the name");

    for call in [Account::create_later, Account::create_account] {
        account.update(cx, call);
        native.update(draw);
    }
    assert_eq!(
        name(&mut native),
        "",
        "a new account step kept the old name"
    );
    let takes_the_keys = native.update(|window, cx| {
        let field = &view.read(cx).launcher().read(cx).fields.name;
        field.focused(window, cx)
    });
    assert!(takes_the_keys, "a name typed at once went nowhere");
}

#[gpui_kit::test]
fn the_address_field_shows_where_the_session_moved_it(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    native.update(|window, cx| type_into("endpoint/field", "10.0.0.5:8844", window, cx));
    let session = entities(&view, &mut native).session.clone();
    session.update(cx, |session, cx| {
        let mut state = session.get().clone();
        state.endpoint = "http://127.0.0.1:1".into();
        session.seed(state, cx);
    });
    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "TextInput", "Workspace name, link or address")["value"],
        "http://127.0.0.1:1"
    );
    native.update(|window, cx| type_into("endpoint/field", "10.0.0.6:8844", window, cx));
    let typed = session.read_with(cx, |session, _| session.get().endpoint.clone());
    assert_eq!(typed, "10.0.0.6:8844");
}

#[gpui_kit::test]
fn the_address_fields_example_is_a_networks_name(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    let example = native.update(|_, cx| {
        let field = &view.read(cx).launcher().read(cx).fields.endpoint;
        field
            .state
            .read(cx)
            .presentation()
            .placeholder()
            .to_string()
    });
    assert_eq!(example, "home-net-5f3a9c21");
}

#[gpui_kit::test]
fn the_reaching_line_names_the_address_the_connect_was_started_with(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    let session = entities(&view, &mut native).session.clone();
    let (node, _) = super::entities::tests::source(|_| {
        Err(noded_client::Error::Unreachable(noded_client::words::own(
            "error sending request",
        )))
    });
    session.update(cx, |session, cx| {
        session.connect_through("http://127.0.0.1:1".into(), node, cx)
    });
    let nodes = native.update(draw);
    find(&nodes, "Status", "Reaching http://127.0.0.1:1…");
    native.update(|window, cx| type_into("endpoint/field", "http://127.0.0.1:19", window, cx));
    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "TextInput", "Workspace name, link or address")["value"],
        "http://127.0.0.1:19"
    );
    find(&nodes, "Status", "Reaching http://127.0.0.1:1…");
}

#[gpui_kit::test]
fn add_a_device_opens_with_its_code_field_empty(cx: &mut TestAppContext) {
    let (view, mut native) = open((seeds::desk(), Overlay::Approve), cx);
    native.update(|window, cx| type_into("approve-code/field", "ABCD-EFGH", window, cx));
    let nodes = native.update(draw);
    assert_eq!(find(&nodes, "TextInput", "Code")["value"], "ABCD-EFGH");
    super::layers::tests::show(&view, None, &mut native);
    native.update(draw);
    super::layers::tests::show(&view, Some(Overlay::Approve), &mut native);
    let nodes = native.update(draw);
    assert_eq!(
        find(&nodes, "TextInput", "Code")["value"],
        "",
        "the code field kept the last code"
    );
}

#[gpui_kit::test]
fn an_approved_device_is_waited_for_and_its_code_may_be_typed_again(cx: &mut TestAppContext) {
    use ducktape_host::session::Approving;
    let (app, _, view, mut native) = super::layers::tests::open_console(seeds::desk(), cx);
    super::layers::tests::show(&view, Some(Overlay::Approve), &mut native);
    native.update(draw);
    native.update(|_, cx| {
        app.account.update(cx, |account, cx| {
            let mut state = account.get().clone();
            state.approve = Approving::Sent("A1F3 09C2".into());
            account.seed(state, None, None, cx);
        })
    });
    let nodes = native.update(draw);
    find(&nodes, "Label", "A1F3 09C2");
    find(&nodes, "Label", "Waiting for the new device");
    find(&nodes, "Button", "Close");
    native.update(|window, cx| press("approve", "approve-again", window, cx));
    let nodes = native.update(draw);
    assert_eq!(find(&nodes, "TextInput", "Code")["value"], "");
}

/// The list of networks `seed` opens as a window of its own, where each program has one.
fn networks_in_their_own_window(
    mut seed: Seed,
    cx: &mut TestAppContext,
) -> (Entities, VisualTestContext) {
    seed.prefs.layout = Some(crate::backend::Layout::Headless);
    let (view, mut native) = open((seed, Overlay::Network), cx);
    native.run_until_parked();
    let app = entities(&view, &mut native);
    let menu = app.windows.read_with(&native, |windows, _| {
        let network = crate::shell::WindowKind::Dialog(Overlay::Network);
        let open = windows.by_window().iter();
        let (key, _) = { open }
            .find(|(_, own)| own.kind == network)
            .expect("the menu's window");
        windows.handles()[key]
    });
    (app, VisualTestContext::from_window(menu, &native))
}

#[gpui_kit::test]
fn a_separate_windows_network_menu_marks_the_current_one(cx: &mut TestAppContext) {
    let nodes = networks_in_their_own_window(two_testkits(), cx)
        .1
        .update(draw);
    find(&nodes, "Menu", "Workspaces");
    find(&nodes, "MenuItemRadio", "testkit#01010101 (current)");
    find(&nodes, "MenuItemRadio", "testkit#02020202");
    let rows = nodes
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["role"] == "MenuItemRadio")
        .count();
    assert_eq!(rows, 2, "the network's second node got a row of its own");
    find(&nodes, "MenuItem", "Add a workspace…");
    find(&nodes, "MenuItem", "Manage workspaces…");
}

#[gpui_kit::test]
fn the_rail_has_a_tile_per_network_in_place_of_the_switcher(cx: &mut TestAppContext) {
    let mut seed = two_testkits();
    seed.prefs.layout = Some(crate::backend::Layout::Sidebar);
    let (_view, mut native) = open(seed, cx);
    let nodes = native.update(draw);
    let is_the_switcher = |node: &serde_json::Value| node["id"] == "shell:network-switcher";
    assert!(
        !nodes.as_array().unwrap().iter().any(is_the_switcher),
        "the rail stands in for the switcher"
    );
    find(&nodes, "Toolbar", "Workspaces");
    find(&nodes, "Button", "testkit#01010101, current workspace");
    find(&nodes, "Button", "testkit#02020202, connecting");
    let tiles = (nodes.as_array().unwrap().iter())
        .filter(|node| {
            let id = node["id"].as_str().unwrap_or_default();
            id.starts_with("shell:network-rail/http")
        })
        .count();
    assert_eq!(tiles, 2, "the network's second node got a tile of its own");
    find(&nodes, "Button", "Add a workspace…");
    find(&nodes, "Button", "Manage workspaces…");
}

/// The node at port `node` of the testkit founded as `network`.
fn testkit(node: u16, network: u8) -> crate::backend::RecentEndpoint {
    crate::backend::RecentEndpoint {
        url: format!("http://127.0.0.1:{node}"),
        network: "testkit".into(),
        founded: network.into(),
        genesis: Some([network; 32]),
        ..Default::default()
    }
}

fn two_testkits() -> Seed {
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.screen = Screen::Desk;
    seed.session.connected = true;
    seed.session.network = "testkit".into();
    seed.session.connected_rpc = "http://127.0.0.1:1".into();
    let nodes = [(1, 1), (2, 2), (3, 1)].map(|(node, network)| testkit(node, network));
    seed.known = ducktape_host::session::KnownState::reached(nodes.into());
    seed
}

#[gpui_kit::test]
fn settings_networks_lists_each_network_and_its_page_offers_each_of_its_nodes(
    cx: &mut TestAppContext,
) {
    use crate::shell::layers::tests::press;
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.screen = Screen::Desk;
    seed.session.connected = true;
    seed.session.network = "testkit".into();
    seed.session.connected_rpc = "http://127.0.0.1:1".into();
    let node = |url: &str, network: &str, founded| crate::backend::RecentEndpoint {
        url: url.into(),
        network: network.into(),
        founded,
        genesis: Some([founded as u8; 32]),
        ..Default::default()
    };
    seed.known = ducktape_host::session::KnownState::reached(vec![
        node("http://127.0.0.1:1", "testkit", 1),
        node("http://127.0.0.1:2", "away", 2),
        node("http://127.0.0.1:3", "testkit", 1),
    ]);
    let (_view, mut native) = open((seed, Overlay::Settings(SettingsPage::Networks)), cx);
    let offered = |nodes: &serde_json::Value, begins: &str| {
        (nodes.as_array().unwrap().iter()).any(|node| told::word(node, "name").starts_with(begins))
    };
    let used = "Use http://127.0.0.1:1";
    let list = native.update(draw);
    find(&list, "Button", "Open testkit");
    find(&list, "Button", "Open away");
    find(&list, "Button", "Add a workspace…");
    press("Open testkit", &mut native);
    let testkit = native.update(draw);
    find(&testkit, "Button", "Use http://127.0.0.1:3");
    find(&testkit, "Button", "Forget http://127.0.0.1:3");
    find(&testkit, "Button", "Forget testkit");
    assert!(
        !offered(&testkit, "Forget http://127.0.0.1:1"),
        "the node in hand is forgotten under the app"
    );
    assert!(
        !offered(&testkit, used),
        "the node in hand is offered again"
    );
    press("Back to Workspaces", &mut native);
    press("Open away", &mut native);
    let away = native.update(draw);
    find(&away, "Button", "Use http://127.0.0.1:2");
    find(&away, "Button", "Forget away");
    assert!(
        !offered(&away, "Forget http://127.0.0.1:2"),
        "a network goes unasked with its last node"
    );
    for page in [&list, &testkit, &away] {
        assert!(
            !offered(page, "Switch to "),
            "Settings switches workspaces, as the rail and Search do"
        );
    }
}

fn keeps_away(app: &Entities, native: &mut VisualTestContext) {
    let away = crate::backend::RecentEndpoint {
        url: "http://127.0.0.1:2".into(),
        network: "away".into(),
        founded: 2,
        genesis: Some([2; 32]),
        ..Default::default()
    };
    (app.known).update(native, |known, cx| known.note(away, None, cx));
    native.run_until_parked();
}

fn kept_networks(app: &Entities, native: &VisualTestContext) -> Vec<String> {
    app.known.read_with(native, |known, _| {
        let networks = known.get().networks.iter();
        networks.map(|record| record.network.clone()).collect()
    })
}

#[gpui_kit::test]
fn settings_forgets_a_network_only_once_its_question_is_answered(cx: &mut TestAppContext) {
    use crate::shell::layers::tests::press;
    let networks = Overlay::Settings(SettingsPage::Networks);
    let (view, mut native) = open((seeds::desk(), networks), cx);
    let app = entities(&view, &mut native);
    keeps_away(&app, &mut native);
    press("Open away", &mut native);
    press("Forget away", &mut native);
    let asked = native.update(draw);
    find(&asked, "Heading", "Forget away?");
    assert_eq!(kept_networks(&app, &native), ["away"], "forgotten unasked");
    press("Cancel", &mut native);
    find(&native.update(draw), "Button", "Back to Workspaces");
    press("Forget away", &mut native);
    press("Forget this workspace", &mut native);
    assert_eq!(kept_networks(&app, &native), [""; 0]);
    let list = native.update(draw);
    find(&list, "Heading", "Workspaces");
    assert!(
        list.to_string()
            .contains("This computer has joined no workspace yet."),
        "an empty list asks for one to be chosen: {list}"
    );
}

#[gpui_kit::test]
fn a_recent_network_is_forgotten_only_once_its_question_is_answered(cx: &mut TestAppContext) {
    use crate::shell::layers::tests::press;
    let (view, mut native) = open(Seed::boot(), cx);
    let app = entities(&view, &mut native);
    keeps_away(&app, &mut native);
    let forget = |native: &mut VisualTestContext| {
        let nodes = native.update(draw);
        let at = middle(&nodes, "shell:forget/http://127.0.0.1:2");
        native.simulate_click(at, gpui_kit::Modifiers::none());
        native.run_until_parked();
    };
    forget(&mut native);
    find(&native.update(draw), "Heading", "Forget away?");
    assert_eq!(kept_networks(&app, &native), ["away"], "forgotten unasked");
    press("Cancel", &mut native);
    find(&native.update(draw), "Heading", "Connect to a workspace");
    forget(&mut native);
    press("Forget this workspace", &mut native);
    assert_eq!(kept_networks(&app, &native), [""; 0]);
    find(&native.update(draw), "Heading", "Welcome to Ducktape");
}

fn keeps_away_with_its_node(app: &Entities, native: &mut VisualTestContext) {
    keeps_away(app, native);
    app.common.local_nodes.update(native, |nodes, cx| {
        let away = ("away".to_owned(), 2);
        let run = ducktape_host::session::NodeRun::Stopped;
        nodes.seed("/nodes/away".into(), away, run, cx)
    });
    native.run_until_parked();
}

#[gpui_kit::test]
fn recent_forgets_no_network_whose_node_the_app_keeps(cx: &mut TestAppContext) {
    let forgets = "shell:forget/http://127.0.0.1:2";
    let offers = |nodes: &serde_json::Value| {
        let nodes = nodes.as_array().unwrap();
        nodes.iter().any(|node| node["id"] == forgets)
    };
    let (view, mut native) = open(Seed::boot(), cx);
    let app = entities(&view, &mut native);
    keeps_away(&app, &mut native);
    let recent = native.update(draw);
    assert!(
        offers(&recent),
        "a network with no node here stays for good"
    );
    native.simulate_click(middle(&recent, forgets), gpui_kit::Modifiers::none());
    native.run_until_parked();
    find(&native.update(draw), "Heading", "Forget away?");
    keeps_away_with_its_node(&app, &mut native);
    let recent = native.update(draw);
    find(&recent, "Heading", "Connect to a workspace");
    assert!(
        !offers(&recent),
        "its node would run on with no list to show it"
    );
}

#[gpui_kit::test]
fn settings_ends_a_network_whose_node_the_app_keeps_and_forgets_it_not(cx: &mut TestAppContext) {
    let networks = Overlay::Settings(SettingsPage::Networks);
    let (view, mut native) = open((seeds::desk(), networks), cx);
    let app = entities(&view, &mut native);
    keeps_away_with_its_node(&app, &mut native);
    super::layers::tests::press("Open away", &mut native);
    let page = super::layers::tests::drawn(&mut native);
    let shown = |name: &str| super::layers::tests::named(&page, name);
    assert!(shown("End away"), "{page:?}");
    assert!(!shown("Forget away"), "{page:?}");
}

fn testpond_page(url: &str, cx: &mut TestAppContext) -> (Entity<WindowRoot>, VisualTestContext) {
    let mut seed = seeds::desk();
    seed.session.network = "testpond-9".into();
    seed.session.founded = 9;
    seed.session.connected_rpc = url.into();
    let node = crate::backend::RecentEndpoint {
        url: url.into(),
        network: "testpond-9".into(),
        founded: 9,
        genesis: Some([9; 32]),
        ..Default::default()
    };
    seed.known = ducktape_host::session::KnownState::reached(vec![node]);
    let networks = Overlay::Settings(SettingsPage::Networks);
    let (view, mut native) = open((seed, networks), cx);
    activate(&mut native);
    super::layers::tests::press("Open testpond-9", &mut native);
    (view, native)
}

#[gpui_kit::test]
fn a_network_a_test_says_is_known_is_never_asked_anything_at_its_address(cx: &mut TestAppContext) {
    let node = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = node.local_addr().unwrap();
    let (_page, native) = testpond_page(&format!("http://{address}"), cx);
    native.run_until_parked();
    let tests_own = std::net::TcpStream::connect(address).unwrap();
    let (_, first) = node.accept().unwrap();
    assert_eq!(first, tests_own.local_addr().unwrap(), "the app came first");
}

#[gpui_kit::test]
fn settings_leads_from_the_halo_to_the_pages_a_view_puts_there_for_this_computer(
    cx: &mut TestAppContext,
) {
    use super::entities::DialogShown;
    use ducktape_host::runtime::menus::ProgramRow;
    const COMPUTERS: &str = "owner/computers";
    let (view, mut native) = testpond_page("http://127.0.0.1:1", cx);
    let app = entities(&view, &mut native);
    let unplaced = [("name", "Computers")];
    let placed = [
        ("name", "Computers"),
        ("places", "this-computer icons/server.svg This computer,"),
    ];
    let leads_to = |role: &'static str, says: &[(&str, &str)], native: &mut VisualTestContext| {
        crate::runtime::seat_started_for_test(&app.net.network, COMPUTERS, says);
        let roles = abi::Roles::from_iter([(role, COMPUTERS)]);
        app.net.network.roster().bind(Some(roles));
        let listed = crate::runtime::Roster::listing(&[COMPUTERS]);
        app.rail
            .update(native, |rail, cx| rail.read_off(listed, cx));
        native.run_until_parked();
        let overlay = app.windows.read_with(native, |windows, _| {
            let console = windows.console().expect("the console");
            windows.own(console).expect("its entities").overlay.clone()
        });
        overlay.read_with(native, |overlay, _| {
            let shown = overlay.get().states.as_ref().map(|states| &states.shown);
            let Some(DialogShown::Networks(networks)) = shown else {
                panic!("Settings › Workspaces is not open");
            };
            let rows = networks.computer.clone().expect("every program was read");
            let page = |its: ProgramRow| (its.program, its.row.route.unwrap_or_default());
            rows.into_iter().map(page).collect::<Vec<_>>()
        })
    };
    let said = [(
        "menus",
        r#"[{"menu":"computer","route":"mine","icon":"icons/server.svg","name":"What runs here"}]"#,
    )];
    let (halo, validators) = (abi::role::HALO, abi::role::VALIDATORS);
    assert_eq!(leads_to(halo, &unplaced, &mut native), []);
    let its_place = (COMPUTERS, "this-computer".to_owned());
    assert_eq!(leads_to(halo, &placed, &mut native), [its_place]);
    assert_eq!(leads_to(validators, &placed, &mut native), []);
    let its_row = (COMPUTERS, "mine".to_owned());
    assert_eq!(leads_to(halo, &said, &mut native), [its_row]);
}

fn copied(native: &mut VisualTestContext) -> Option<String> {
    let copied = native.read_from_clipboard().and_then(|item| item.text());
    native.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
    copied
}

#[gpui_kit::test]
fn a_press_on_a_nodes_address_copies_it_and_shows_that_it_did(cx: &mut TestAppContext) {
    use super::layers::tests::{native as control, press, show};
    use ducktape_host::session::NodeRun;
    const URL: &str = "http://127.0.0.1:53244";
    const MOVED: &str = "http://127.0.0.1:53245";
    let (view, mut native) = testpond_page(URL, cx);
    let nodes = entities(&view, &mut native).common.local_nodes.clone();
    nodes.update(&mut native, |nodes, cx| {
        let run = NodeRun::Running {
            address: URL.into(),
            refused: None,
        };
        nodes.seed("/nodes/9".into(), ("testpond-9".into(), 9), run, cx)
    });
    let shown = |native: &mut VisualTestContext| {
        native.update(draw);
        native.update(|window, _| window.drawn_as("done-for-a-moment").count())
    };
    assert_eq!(shown(&mut native), 0);
    assert_eq!(told::spoken(&mut native), None);
    let said = |native: &mut VisualTestContext| told::spoken(native).map(|(_, said)| said);
    let addresses = [
        "Copy 127.0.0.1:53244",
        "Copy this computer’s address, 127.0.0.1:53244",
    ];
    for (nth, address) in addresses.into_iter().enumerate() {
        press(address, &mut native);
        assert_eq!(copied(&mut native).as_deref(), Some(URL), "{address}");
        assert_eq!(shown(&mut native), nth + 1, "{address}");
        assert_eq!(said(&mut native).as_deref(), Some("Copied"), "{address}");
    }

    nodes.update(&mut native, |nodes, cx| {
        let run = NodeRun::Running {
            address: MOVED.into(),
            refused: None,
        };
        nodes.seed("/nodes/9".into(), ("testpond-9".into(), 9), run, cx)
    });
    let stands_with_what_it_marks = addresses.len() + 1;
    assert_eq!(shown(&mut native), stands_with_what_it_marks);
    let moved = "Copy this computer’s address, 127.0.0.1:53245";
    press(moved, &mut native);
    assert_eq!(copied(&mut native).as_deref(), Some(MOVED));
    assert_eq!(shown(&mut native), addresses.len());

    let refusal = gpui_kit::ClipboardWriteError::Denied("NotAllowedError".into());
    native.refuse_clipboard_writes(Some(refusal));
    press(addresses[0], &mut native);
    native.run_until_parked();
    assert_eq!(copied(&mut native).as_deref(), Some("before"));
    let refused = "This was not copied. Press copy again.";
    assert_eq!(said(&mut native).as_deref(), Some(refused));
    native.refuse_clipboard_writes(None);

    roving::press_by_key(&mut native, "shell:settings/node/address");
    assert_eq!(copied(&mut native).as_deref(), Some(MOVED));

    show(&view, Some(Overlay::Menu(Popover::Node)), &mut native);
    native.update(|window, cx| {
        draw(window, cx);
        let row = control(None, "copy-node", window, cx);
        ducktape_host::ax::natives::press(&row, "click", window, cx)
            .unwrap_or_else(|(_, why)| panic!("{why}"));
    });
    assert_eq!(copied(&mut native).as_deref(), Some(URL));
}

#[gpui_kit::test]
fn a_node_that_has_yet_to_answer_is_starting_in_settings_and_offers_what_mends_it(
    cx: &mut TestAppContext,
) {
    use super::layers::tests::{drawn, named, press};
    use ducktape_host::session::NodeRun;
    const URL: &str = "http://127.0.0.1:53244";
    let (view, mut native) = testpond_page(URL, cx);
    let nodes = entities(&view, &mut native).common.local_nodes.clone();
    let seeds = |run: NodeRun, native: &mut VisualTestContext| {
        nodes.update(native, |nodes, cx| {
            nodes.seed("/nodes/9".into(), ("testpond-9".into(), 9), run, cx)
        });
        drawn(native)
    };
    let (address, refused) = (URL.to_owned(), None);
    let running = seeds(NodeRun::Running { address, refused }, &mut native);
    for said in ["Running", "Stop", "Restart"] {
        assert!(named(&running, said), "{said}: {running:?}");
    }
    assert!(!named(&running, "Update and start"), "{running:?}");

    let (address, refused) = (URL.to_owned(), None);
    let comes_up = seeds(NodeRun::ComingUp { address, refused }, &mut native);
    let unheard = "It has started and has not answered yet.";
    for said in ["Starting", unheard, "Stop", "Update and start"] {
        assert!(named(&comes_up, said), "{said}: {comes_up:?}");
    }
    for untrue in ["Running", "Restart"] {
        assert!(!named(&comes_up, untrue), "{untrue}: {comes_up:?}");
    }
    press("Update and start", &mut native);
    let run = nodes.read_with(&native, |nodes, _| {
        nodes.runs().get(std::path::Path::new("/nodes/9")).cloned()
    });
    let its_address = Some(URL.to_owned());
    let renewing = NodeRun::Renewing {
        percent: 0,
        address: its_address,
    };
    assert_eq!(run, Some(renewing));
}

#[gpui_kit::test]
fn a_node_macos_keeps_from_the_devices_at_home_shows_where_to_allow_it_until_it_is(
    cx: &mut TestAppContext,
) {
    use super::layers::tests::{drawn, press};
    use ducktape_host::contract::Door;
    use ducktape_host::session::NodeRun;
    const URL: &str = "http://127.0.0.1:53244";
    const ALLOW: &str = "Open settings";
    let (view, mut native) = testpond_page(URL, cx);
    let nodes = entities(&view, &mut native).common.local_nodes.clone();
    let says = |kept_from_beside: bool, native: &mut VisualTestContext| {
        nodes.update(native, |nodes, cx| {
            let run = NodeRun::Running {
                address: URL.into(),
                refused: None,
            };
            let door = Door {
                port: 50_060,
                router: noded_client::wire::OnRouter::Unneeded,
                kept_from_beside,
            };
            nodes.seed("/nodes/9".into(), ("testpond-9".into(), 9), run, cx);
            nodes.seed_door("/nodes/9".into(), door, cx);
        });
        native.update(draw);
        drawn(native).iter().any(|(_, name, _)| name == ALLOW)
    };
    assert!(!says(false, &mut native));
    assert!(says(true, &mut native));
    press(ALLOW, &mut native);
    let page = native.opened_url().unwrap();
    assert!(page.ends_with("com.apple.preference.security"), "{page}");
    native.deactivate_window();
    activate(&mut native);
    native.update(draw);
    let still_says = drawn(&mut native).iter().any(|(_, name, _)| name == ALLOW);
    assert!(
        !still_says,
        "the node, which is asked again, answers nothing here"
    );
}

#[gpui_kit::test]
fn a_failure_is_copied_whole_from_its_notice(cx: &mut TestAppContext) {
    use super::layers::tests::{press, toast};
    const SAID: &str = "Ducktape couldn't restart itself: Operation not permitted (os error 1).";
    let (view, mut native) = open(seeds::desk(), cx);
    activate(&mut native);
    let app = entities(&view, &mut native);
    let shown = |native: &mut VisualTestContext| {
        native.update(draw);
        native.update(|window, _| window.drawn_as("done-for-a-moment").count())
    };
    toast(&app, SAID, &mut native);
    assert_eq!(shown(&mut native), 0);
    press("Copy this notice", &mut native);
    assert_eq!(copied(&mut native).as_deref(), Some(SAID));
    assert_eq!(shown(&mut native), 1, "nothing shows that it was copied");
    toast(&app, "Not saved", &mut native);
    assert_eq!(shown(&mut native), 0, "the next failure reads as copied");
}

fn node_status() -> crate::backend::NodeStatus {
    crate::backend::NodeStatus {
        network: "testkit".into(),
        time: 1_790_121_600_000,
        block_time_ms: 1000,
        epoch_length: 64,
        height: 4295,
        tip: [0xb2; 32],
        root: abi::Root([0x41; 32]),
        epoch: 67,
        identity: vec![0x24; 32],
        contract: 1,
        genesis: [0; 32],
        roles: crate::backend::test_roles(),
    }
}

#[gpui_kit::test]
fn a_copy_in_the_node_menu_shows_that_it_copied(cx: &mut TestAppContext) {
    use super::halo_log::tests::click;
    const URL: &str = "http://127.0.0.1:53244";
    let mut seed = seeds::desk();
    seed.session.connected_rpc = URL.into();
    seed.chain.node = Some(node_status());
    let (_, mut native) = open((seed, Overlay::Menu(Popover::Node)), cx);
    let shown = |native: &mut VisualTestContext| {
        native.update(draw);
        native.update(|window, _| window.drawn_as("done-for-a-moment").count())
    };
    assert_eq!(shown(&mut native), 0);
    click(&mut native, "Copy computer address");
    assert_eq!(copied(&mut native).as_deref(), Some(URL));
    assert_eq!(shown(&mut native), 1);
}

#[gpui_kit::test]
fn a_node_reached_without_an_address_offers_none_to_copy(cx: &mut TestAppContext) {
    use super::layers::tests::{drawn, named, show};
    let (view, mut native) = testpond_page("https://ab.cd.invalid", cx);
    let copies = |native: &mut VisualTestContext| -> Vec<String> {
        let names = drawn(native).into_iter().map(|(_, name, _)| name);
        names.filter(|name| name.starts_with("Copy")).collect()
    };
    assert_eq!(copies(&mut native), Vec::<String>::new());
    show(&view, Some(Overlay::Menu(Popover::Node)), &mut native);
    assert_eq!(copies(&mut native), Vec::<String>::new());

    assert!(!named(&drawn(&mut native), "Computer actions"));
    native.update(draw);
    let keys = native.update(overlays::focused_node);
    assert_eq!(keys, Some((gpui_kit::Role::Group, "Computer".to_owned())));
}

#[gpui_kit::test]
fn the_bell_says_what_is_unread_and_opens_and_closes_its_menu(cx: &mut TestAppContext) {
    use crate::runtime::notify::{CenterHandle, Permission, Settings};
    let mut seed = Seed::boot();
    let center = CenterHandle::default();
    seed.center = center.clone();
    seed.roster = Default::default();
    seed.screen = Screen::Desk;
    seed.session.connected = true;
    seed.session.network = "testkit".into();
    let bell = Overlay::Menu(Popover::Notifications);
    let (view, mut native) = open((seed, bell), cx);

    let nodes = native.update(draw);
    find(&nodes, "Button", "Notifications");
    find(&nodes, "Dialog", "Notifications");

    let silent = Settings {
        banners: true,
        in_front: false,
        views: [(
            String::new(),
            [("chat".to_owned(), Permission::Silent)].into(),
        )]
        .into(),
        other_network: Default::default(),
        unasked: None,
    };
    let now = crate::runtime::notify::wall();
    let post = |title: &str, tag: &str| view_wire::methods::Notification {
        title: title.into(),
        body: "@grace look".into(),
        tag: tag.into(),
        link: "duck://chat/design".into(),
        ..Default::default()
    };
    {
        let mut center = center.lock();
        center.post(
            "",
            &silent,
            "chat",
            "Chat",
            post("Ada mentioned you", "#design"),
            now,
        );
        center.post(
            "",
            &silent,
            "chat",
            "Chat",
            post("Ada mentioned you", "#design"),
            now,
        );
        center.post(
            "",
            &silent,
            "chat",
            "Chat",
            post("Lin", "direct"),
            now - 3 * 86_400,
        );
    }
    let app = entities(&view, &mut native);
    app.notifications.update(&mut native, |it, cx| {
        it.refresh(cx);
    });
    let nodes = native.update(draw);
    find(&nodes, "Button", "Notifications, 2 unread");
    let overlays = native.update(|_, cx| view.read(cx).overlays());
    for open in [false, true] {
        native.update(|_, cx| overlays.update(cx, |it, cx| it.toggle(bell, cx)));
        assert_eq!(
            native.update(|_, cx| *overlays.read(cx).get()),
            open.then_some(bell)
        );
        native.update(draw);
        native.update(draw);
    }

    center.lock().mark_all_read("");
    app.notifications.update(&mut native, |it, cx| {
        it.refresh(cx);
    });
    let nodes = native.update(draw);
    find(&nodes, "Button", "Notifications");
}

#[gpui_kit::test]
fn a_click_inside_an_overlay_card_leaves_it_open(cx: &mut TestAppContext) {
    for (overlay, name) in [
        (Overlay::Settings(SettingsPage::Appearance), "Settings"),
        (Overlay::Menu(Popover::Node), "Computer status"),
    ] {
        let (view, mut native) = open((seeds::desk(), overlay), cx);
        let nodes = native.update(|window, cx| {
            draw(window, cx);
            crate::shell::layers::tests::natives("shell", window, cx)
        });
        let card = find(&nodes, "Dialog", name);
        let at = |n: usize| card["bounds"][n].as_f64().unwrap() as f32;
        native.simulate_click(
            gpui_kit::point(px(at(0) + 8.), px(at(1) + 8.)),
            gpui_kit::Modifiers::none(),
        );
        let open = native.update(|_, cx| *view.read(cx).overlays().read(cx).get());
        assert_eq!(open, Some(overlay), "a click inside {name} closed it");
    }
}

#[gpui_kit::test]
fn the_unread_badge_has_one_shape_wherever_the_bell_hangs(cx: &mut TestAppContext) {
    use crate::runtime::notify::{CenterHandle, Permission, Settings};
    let silent = Settings {
        banners: true,
        in_front: false,
        views: [(
            String::new(),
            [("chat".to_owned(), Permission::Silent)].into(),
        )]
        .into(),
        other_network: Default::default(),
        unasked: None,
    };
    let mut shapes = Vec::new();
    for layout in [DrawnLayout::Bar, DrawnLayout::Sidebar] {
        let mut seed = seeds::desk().drawn_as(layout);
        let center = CenterHandle::default();
        seed.center = center.clone();
        let (view, mut native) = open(seed, cx);
        {
            let mut center = center.lock();
            let now = crate::runtime::notify::wall();
            for n in 0..120 {
                let note = view_wire::methods::Notification {
                    title: format!("note {n}"),
                    body: "look".into(),
                    tag: format!("tag-{n}"),
                    link: "duck://chat/design".into(),
                    ..Default::default()
                };
                center.post("", &silent, "chat", "Chat", note, now);
            }
        }
        let app = entities(&view, &mut native);
        app.notifications
            .update(&mut native, |it, cx| it.refresh(cx));
        let nodes = native.update(|window, cx| {
            draw(window, cx);
            crate::shell::layers::tests::natives("shell", window, cx)
        });
        let badge = nodes
            .as_array()
            .unwrap()
            .iter()
            .find(|node| {
                node["role"] == "Status"
                    && node["name"]
                        .as_str()
                        .is_some_and(|name| name.ends_with("unread notifications"))
            })
            .unwrap_or_else(|| panic!("no unread badge in {layout:?}"));
        let at = |n: usize| badge["bounds"][n].as_f64().unwrap();
        shapes.push((layout, badge["name"].clone(), [at(0), at(1), at(2), at(3)]));
    }
    let [(_, _, one), (_, _, other)] = [&shapes[0], &shapes[1]].map(Clone::clone);
    let spanned = |b: [f64; 4]| (b[2] - b[0], b[3] - b[1]);
    assert_eq!(spanned(one), spanned(other), "{shapes:?}");
}

#[gpui_kit::test]
fn a_link_that_only_reads_offers_no_account_and_no_other_network(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::reads_only_for_test(true);
    for layout in [DrawnLayout::Bar, DrawnLayout::Sidebar] {
        let mut seed = seeds::desk().drawn_as(layout);
        seed.account.key = crate::backend::KeySeat::Closed;
        seed.account.reads_only = true;
        let (_view, mut native) = open(seed, cx);
        let nodes = native.update(draw);
        let drawn = |id: &str| {
            let nodes = nodes.as_array().expect("nodes");
            nodes.iter().any(|node| node["id"] == format!("shell:{id}"))
        };
        assert!(drawn("settings"), "{layout:?}: no bar in {nodes}");
        assert!(
            nodes.to_string().contains("Read only"),
            "{layout:?}: {nodes}"
        );
        for gone in [
            "sign-in",
            "rail-account",
            "network-rail/add",
            "network-rail/manage",
        ] {
            assert!(!drawn(gone), "{layout:?}: {gone} in {nodes}");
        }
    }
    ducktape_host::contract::testing::reads_only_for_test(false);
}

#[gpui_kit::test]
fn an_app_that_only_reads_has_no_page_for_networks_in_its_settings(cx: &mut TestAppContext) {
    let settings = Overlay::Settings(SettingsPage::Appearance);
    for reads_only in [false, true] {
        ducktape_host::contract::testing::reads_only_for_test(reads_only);
        let (_view, mut native) = open((seeds::desk(), settings), cx);
        let nodes = native.update(draw);
        find(&nodes, "Tab", "Appearance");
        let mut nodes = nodes.as_array().expect("nodes").iter();
        let has_networks = nodes.any(|node| node["role"] == "Tab" && node["name"] == "Workspaces");
        assert_eq!(has_networks, !reads_only);
    }
    ducktape_host::contract::testing::reads_only_for_test(false);
}

#[gpui_kit::test]
fn a_link_that_opens_nothing_any_more_says_so_and_asks_for_no_key(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.screen = Screen::Unlock { awaiting: false };
    seed.account.reads_only = true;
    let (_view, mut native) = open(seed, cx);
    let nodes = native.update(draw);
    find(&nodes, "Button", "Try again");
    let said = nodes.to_string();
    assert!(said.contains("This link no longer opens"), "{said}");
    for asks in ["Unlock", "Sign in to", "Read without a key"] {
        assert!(!said.contains(asks), "{asks}: {said}");
    }
}

#[gpui_kit::test]
fn the_account_button_waits_until_the_account_is_known(cx: &mut TestAppContext) {
    use crate::backend::KeySeat;
    let opened = || KeySeat::Open("ab".into());
    let ada = Some(Some((7, "ada".to_string())));
    let cases = [
        (KeySeat::Opening, None, None),
        (opened(), None, None),
        (KeySeat::Closed, None, Some(("shell:sign-in", "Sign in"))),
        (
            opened(),
            Some(None),
            Some(("shell:rail-account", "Create account")),
        ),
        (opened(), ada, Some(("shell:rail-account", "Account: ada"))),
    ];
    for layout in [DrawnLayout::Bar, DrawnLayout::Sidebar] {
        for (key, account, expected) in cases.clone() {
            let mut seed = seeds::desk().drawn_as(layout);
            seed.account.key = key.clone();
            seed.account.account = account.clone();
            let (_view, mut native) = open(seed, cx);
            let nodes = native.update(draw);
            let nodes = nodes.as_array().unwrap();
            let bar_drawn = nodes.iter().any(|node| node["id"] == "shell:settings");
            assert!(bar_drawn, "{layout:?} {key:?}: no bar in {nodes:?}");
            let drawn: Vec<(&str, &str)> = nodes
                .iter()
                .filter(|node| node["id"] == "shell:sign-in" || node["id"] == "shell:rail-account")
                .map(|node| {
                    let id = node["id"].as_str().unwrap_or_default();
                    (id, node["name"].as_str().unwrap_or_default())
                })
                .collect();
            assert_eq!(
                drawn,
                Vec::from_iter(expected),
                "{layout:?} {key:?} {account:?}"
            );
        }
    }
}
