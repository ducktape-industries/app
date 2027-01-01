//! What a person who hears the shell, or reaches it by keys, is told: what a press did where nothing near the keys says
//! so, a setting's hint, the words to write down, which of two windows a button is of; and that a pointer's press has
//! the room it needs.
use super::*;
use crate::shell::layers::tests::open_now;
use ducktape_host::locale::Words;
use serde_json::Value;

/// What the window tells assistive technology now.
pub(in crate::shell) fn told(native: &mut VisualTestContext) -> Vec<Value> {
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    native.update(draw);
    native.update(|window, _| sent(window))
}

fn sent(window: &mut gpui_kit::Window) -> Vec<Value> {
    let tree = window.sent_a11y_tree();
    let nodes = ducktape_host::ax::snapshot("shell", tree.as_ref(), window, true);
    let told = nodes.iter().map(|node| serde_json::to_value(node).unwrap());
    told.collect()
}

pub(in crate::shell) fn word<'a>(node: &'a Value, key: &str) -> &'a str {
    node[key].as_str().unwrap_or_default()
}

fn offers(node: &Value, action: &str) -> bool {
    let actions = node["actions"].as_array();
    actions.is_some_and(|actions| actions.iter().any(|offered| offered == action))
}

/// What the window said last with no word of its own to say it, and by which node. It stands behind a dialog, where the
/// door tells of nothing and a screen reader hears it all the same.
pub(super) fn spoken(
    native: &mut VisualTestContext,
) -> Option<(gpui_kit::accesskit::NodeId, String)> {
    told(native);
    let (tree, pixel) = native.update(|window, _| {
        let pixel = f64::from(window.scale_factor());
        (window.sent_a11y_tree(), pixel)
    });
    let tree = tree?;
    let voice = tree.nodes.iter().find(|(_, node)| {
        let is_unseen =
            |bounds: gpui_kit::accesskit::Rect| (bounds.width() <= pixel) & (bounds.height() > 0.);
        (node.role() == gpui_kit::Role::Status) & node.bounds().is_some_and(is_unseen)
    });
    voice.map(|(id, node)| (*id, node.label().unwrap_or_default().to_owned()))
}

fn said_last(native: &mut VisualTestContext) -> String {
    spoken(native).map(|(_, said)| said).unwrap_or_default()
}

#[gpui_kit::test]
fn the_same_words_said_twice_are_said_twice(cx: &mut TestAppContext) {
    let (_, mut native) = open(seeds::desk(), cx);
    activate(&mut native);
    assert_eq!(spoken(&mut native), None);
    let say = |native: &mut VisualTestContext| {
        native.update(|_, cx| crate::shell::spoken::say(Words::as_is("Copied"), cx));
        spoken(native).expect("the window said nothing")
    };
    let first = say(&mut native);
    let second = say(&mut native);
    assert_eq!([&*first.1, &*second.1], ["Copied", "Copied"]);
    assert_ne!(first.0, second.0, "one node says one word once");
}

#[gpui_kit::test]
fn what_is_copied_in_a_dialog_is_said(cx: &mut TestAppContext) {
    let sessions = Overlay::Settings(SettingsPage::Sessions);
    let (_, mut native) = open((seeds::desk(), sessions), cx);
    activate(&mut native);
    roving::tab_to(&mut native, "shell:sessions/socket/copy");
    assert_eq!(spoken(&mut native), None);
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    native.simulate_keystrokes("enter");
    native.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    assert_eq!(said_last(&mut native), "Copied");
}

#[gpui_kit::test]
fn who_has_the_keys_is_told_as_a_screen_takes_their_control_away(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    activate(&mut native);
    let have_the_keys = |nodes: &[Value]| -> Vec<String> {
        let is_focused = |node: &&Value| {
            let state = node["state"].as_array();
            state.is_some_and(|state| state.iter().any(|word| word == "focused"))
        };
        let focused = nodes.iter().filter(is_focused);
        focused.map(|node| word(node, "name").to_owned()).collect()
    };
    told(&mut native);
    for name in [
        "Start a workspace",
        "Join with an invite",
        "Workspace name, link or address",
    ] {
        native.simulate_keystrokes("tab");
        assert_eq!(have_the_keys(&told(&mut native)), [name]);
    }

    set_screen(&view, Screen::Unlock { awaiting: false }, &mut native);
    native.run_until_parked();
    let nodes = native.update(|window, _| sent(window));
    assert_eq!(have_the_keys(&nodes).len(), 1, "no draw is asked for here");
}

#[gpui_kit::test]
fn a_screen_on_its_way_is_told(cx: &mut TestAppContext) {
    let (.., mut native) = crate::shell::panes_tests::console(cx);
    activate(&mut native);
    let nodes = told(&mut native);
    let stage = nodes
        .iter()
        .find(|node| word(node, "id").ends_with("view-loading-stage"))
        .expect("a pane whose view is not there says why");
    let says = [
        word(stage, "role"),
        word(stage, "name"),
        word(stage, "live"),
    ];
    assert_eq!(says, ["Status", "Opening the screen…", "polite"]);
}

#[gpui_kit::test]
fn the_size_of_text_picked_by_a_chord_is_said(cx: &mut TestAppContext) {
    let (.., mut native) = crate::shell::panes_tests::console(cx);
    activate(&mut native);
    native.simulate_keystrokes("secondary-=");
    let said = said_last(&mut native);
    assert!(said.starts_with("Text size "), "{said:?}");
}

#[gpui_kit::test]
fn a_networks_tile_moves_by_the_keys_and_says_its_place(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    for (node, network) in [(3, 1), (1, 1), (2, 2)] {
        crate::backend::note_endpoint(testkit(node, network), None);
    }
    let mut seed = two_testkits();
    seed.prefs.layout = Some(crate::backend::Layout::Sidebar);
    let (_, mut native) = open(seed, cx);
    activate(&mut native);
    let tiles = |native: &mut VisualTestContext| -> Vec<String> {
        let nodes = native.update(draw);
        let nodes = nodes.as_array().unwrap().iter();
        nodes
            .map(|node| word(node, "id").to_owned())
            .filter(|id| id.starts_with("shell:network-rail/http"))
            .collect()
    };
    let [first, second] =
        ["1", "2"].map(|port| format!("shell:network-rail/http://127.0.0.1:{port}"));
    assert_eq!(tiles(&mut native), [first.clone(), second.clone()]);
    roving::tab_to(&mut native, &second);
    native.simulate_keystrokes("alt-up");
    assert_eq!(tiles(&mut native), [second.clone(), first.clone()]);
    assert_eq!(roving::focus(&mut native), second, "the keys went with it");
    assert_eq!(said_last(&mut native), "testkit#02020202, 1 of 2");
    native.simulate_keystrokes("alt-up");
    assert_eq!(tiles(&mut native), [second.clone(), first.clone()]);
    native.simulate_keystrokes("alt-down");
    assert_eq!(tiles(&mut native), [first, second]);
}

#[gpui_kit::test]
fn a_settings_hint_is_said_with_its_control(cx: &mut TestAppContext) {
    let settings = Overlay::Settings(SettingsPage::Appearance);
    let (_, mut native) = open((seeds::desk(), settings), cx);
    let nodes = told(&mut native);
    let controls = nodes.iter().filter(|node| {
        let within = !word(node, "id").contains("look/");
        within & ["Switch", "RadioGroup"].contains(&word(node, "role"))
    });
    let silent: Vec<_> = controls
        .filter(|node| word(node, "description").is_empty())
        .map(|node| word(node, "name"))
        .collect();
    assert_eq!(silent, Vec::<&str>::new());
}

#[gpui_kit::test]
fn the_words_to_write_down_are_said_one_by_one_with_their_numbers(cx: &mut TestAppContext) {
    let (view, mut native) = open(Seed::boot(), cx);
    let entities = entities(&view, &mut native);
    native.update(|_, cx| {
        entities.account.update(cx, |account, cx| {
            let state = account.get().clone();
            let words = super::entities::Secret::from(String::from("canoe pond forest"));
            account.seed(state, Some(words), None, cx);
        });
    });
    set_screen(&view, Screen::Phrase, &mut native);
    told(&mut native);
    let tree = native.update(|window, _| window.sent_a11y_tree()).unwrap();
    let nodes: std::collections::HashMap<_, _> = tree.nodes.iter().cloned().collect();
    let is_a_word = |id: &gpui_kit::accesskit::NodeId| {
        let label = nodes[id].label();
        label.is_some_and(|label| label.starts_with("Word "))
    };
    let mut lists = nodes.values().map(|node| node.children());
    let words = lists.find(|children| children.iter().any(is_a_word));
    let words = words.unwrap().iter().filter(|child| is_a_word(child));
    let said: Vec<_> = words.map(|word| nodes[word].label().unwrap()).collect();
    assert_eq!(said, ["Word 1, canoe", "Word 2, pond", "Word 3, forest"]);
}

#[gpui_kit::test]
fn two_windows_of_one_program_are_told_apart_by_what_each_shows(cx: &mut TestAppContext) {
    let windows = [("chat", Some("general")), ("chat", Some("random"))];
    let mut seed = sidebar::sidebar(&["chat"], &windows);
    let desk = seed.layout.as_mut().expect("the desk it opens with");
    desk.carry(crate::ui::layout::Side::Right, None);
    let (_, mut native) = open(seed, cx);
    let nodes = told(&mut native);
    let mut closes: Vec<_> = nodes
        .iter()
        .filter(|node| word(node, "id").ends_with("/close"))
        .map(|node| word(node, "name"))
        .collect();
    closes.sort_unstable();
    assert_eq!(closes.len(), 2, "{closes:?}");
    assert_ne!(closes[0], closes[1]);
}

#[gpui_kit::test]
fn what_a_pointer_presses_is_as_large_as_a_pointer_needs(cx: &mut TestAppContext) {
    let (view, mut native) = open(two_testkits(), cx);
    let least = i64::from(design::height::HIT as i32);
    let small = |place: &str, native: &mut VisualTestContext| -> Vec<String> {
        let nodes = told(native);
        let pressed = nodes.iter().filter(|node| offers(node, "press"));
        pressed
            .filter_map(|node| {
                let edge = |nth: usize| node["bounds"][nth].as_i64().unwrap_or_default();
                let size = [edge(2) - edge(0), edge(3) - edge(1)];
                let fits = size.iter().all(|side| *side >= least);
                (!fits).then(|| format!("{place}: {} is {size:?}", word(node, "id")))
            })
            .collect()
    };
    let mut found = small("the desk", &mut native);
    for page in [
        SettingsPage::Appearance,
        SettingsPage::Notifications,
        SettingsPage::Spotlight,
        SettingsPage::Shortcuts,
        SettingsPage::Networks,
        SettingsPage::Devices,
        SettingsPage::Check,
        SettingsPage::About,
    ] {
        let page = Overlay::Settings(page);
        crate::shell::layers::tests::show(&view, Some(page), &mut native);
        assert_eq!(open_now(&view, &mut native), Some(page));
        found.extend(small(&format!("{page:?}"), &mut native));
    }
    let popovers = [Popover::Notifications, Popover::Account, Popover::Node];
    for popover in popovers {
        crate::shell::layers::tests::show(&view, Some(Overlay::Menu(popover)), &mut native);
        found.extend(small(&format!("{popover:?}"), &mut native));
    }
    crate::shell::layers::tests::show(&view, None, &mut native);
    set_screen(&view, Screen::Connect, &mut native);
    found.extend(small("the first screen", &mut native));
    assert_eq!(found, Vec::<String>::new());
}
