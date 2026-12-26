//! The list as a state machine, moved by what the person, the app and the browser do, and once in the browser itself.
use super::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test;

fn steps(back: usize, forward: usize) -> Steps {
    Steps { back, forward }
}

fn walk(by: isize) -> Vec<Act> {
    vec![Act::Walk { by, drawn: false }]
}

/// The person came to a screen with so many behind it, each by a press.
fn came_to(back: usize) -> List {
    let mut list = List::default();
    list.stands(steps(0, 0));
    for back in 1..=back {
        list.pressed();
        assert_eq!(list.stands(steps(back, 0)), [Act::Add(back..=back)]);
    }
    list
}

#[wasm_bindgen_test]
fn each_screen_gone_to_by_a_press_is_an_entry() {
    let mut list = came_to(2);
    assert_eq!(list.popped(1, false), walk(-1));
    assert!(
        list.walked(steps(1, 1)).is_empty(),
        "the entry is the screen"
    );
    assert_eq!(list.popped(2, true), [Act::Walk { by: 1, drawn: true }]);
    assert!(list.walked(steps(2, 0)).is_empty());
}

#[wasm_bindgen_test]
fn screens_nobody_pressed_for_wait_for_a_press_to_be_entries() {
    let mut list = List::default();
    assert!(list.stands(steps(2, 0)).is_empty());
    assert_eq!(list.pressed(), [Act::Add(1..=2)]);
    assert!(list.pressed().is_empty(), "added twice");
}

#[wasm_bindgen_test]
fn steps_taken_while_the_app_opens_or_walks_are_handed_to_it_at_once_after() {
    let mut again = List::loaded_at(3);
    assert!(again.popped(2, false).is_empty());
    assert_eq!(again.stands(steps(3, 0)), walk(-1));
    assert!(again.popped(1, false).is_empty());
    assert!(again.popped(0, false).is_empty());
    assert!(again.stands(steps(3, 0)).is_empty(), "no answer yet");
    assert_eq!(again.walked(steps(2, 1)), walk(-2));
    assert!(again.walked(steps(0, 3)).is_empty());
}

#[wasm_bindgen_test]
fn a_back_that_left_as_many_screens_goes_on_to_the_entry_it_came_from() {
    let mut list = came_to(1);
    assert_eq!(list.popped(0, false), walk(-1));
    assert_eq!(list.walked(steps(1, 0)), [Act::Go(1)]);
    assert!(list.popped(1, false).is_empty(), "the page went there");
    assert_eq!(list.popped(0, false), walk(-1), "and the person did here");
}

#[wasm_bindgen_test]
fn a_screen_closed_in_the_app_takes_the_list_back_with_it() {
    let mut list = came_to(2);
    list.pressed();
    assert_eq!(list.stands(steps(1, 0)), [Act::Go(-1)]);
    assert!(list.stands(steps(1, 0)).is_empty(), "asked for already");
    assert_eq!(list.popped(0, false), walk(-1), "Back pressed meanwhile");
}

#[wasm_bindgen_test]
fn a_screen_gone_to_after_back_takes_the_place_of_those_ahead() {
    let mut list = came_to(3);
    list.popped(1, false);
    list.walked(steps(1, 2));
    assert_eq!(
        list.stands(steps(2, 0)),
        [Act::Go(1)],
        "no press since Back"
    );
    list.popped(2, false);
    list.popped(1, false);
    list.walked(steps(1, 1));
    list.pressed();
    assert_eq!(list.stands(steps(2, 0)), [Act::Add(2..=2)]);
    assert_eq!(list.top, 2);
}

#[wasm_bindgen_test]
fn a_tab_loaded_again_adds_what_is_ahead_of_it_and_stays() {
    let mut again = List::loaded_at(1);
    assert!(again.stands(steps(1, 2)).is_empty());
    assert_eq!(again.pressed(), [Act::Add(2..=3), Act::Go(-2)]);
}

#[wasm_bindgen_test]
fn more_screens_than_a_browser_keeps_entries_for_are_all_gone_back_to() {
    let Steps { back: most, .. } = Steps::IN_A_TAB;
    let mut list = List::default();
    list.stands(steps(most + 2, 0));
    assert_eq!(list.pressed(), [Act::Add(1..=most)]);
    for left in (0..most + 2).rev() {
        assert_eq!(list.popped(list.at - 1, false), walk(-1));
        let acts = list.walked(steps(left, most + 2 - left));
        assert_eq!(acts, [Act::Go(1)][..usize::from(left >= most)]);
        if let Some(asked) = list.asked {
            list.popped(asked, false);
        }
    }
    assert_eq!(list.at, 0);
}

#[wasm_bindgen_test]
fn an_entry_the_browser_refused_is_added_at_the_next_press() {
    let mut list = came_to(1);
    list.pressed();
    assert_eq!(list.stands(steps(3, 0)), [Act::Add(2..=3)]);
    list.refused(3);
    assert!(list.stands(steps(3, 0)).is_empty());
    assert_eq!(list.pressed(), [Act::Add(3..=3)]);
}

fn entry() -> Option<usize> {
    let state = history().and_then(|list| list.state());
    entry_of(&state.expect("the page's history"))
}

fn went() -> JsFuture {
    JsFuture::from(js_sys::Promise::new(&mut |went, _| {
        crate::node::page()
            .add_event_listener_with_callback("popstate", &went)
            .expect("a listener");
    }))
}

fn handed() -> Option<Signal> {
    TAB.with_borrow_mut(|tab| tab.as_mut()?.unsent.take())
}

#[wasm_bindgen_test]
async fn the_browsers_back_reaches_the_app_and_the_browser_goes_where_the_app_stands() {
    follow();
    assert!(!TabList.is_loaded_again());
    assert_eq!(entry(), Some(0));
    TabList.stands(steps(2, 0));
    assert_eq!(entry(), Some(0), "nothing was pressed");
    let press = web_sys::Event::new("pointerup").expect("an event");
    crate::node::page().dispatch_event(&press).expect("heard");
    assert_eq!(entry(), Some(2));

    let back = went();
    history().and_then(|list| list.back()).expect("goes");
    back.await.expect("went back");
    assert_eq!(entry(), Some(1));
    let handed_back = handed();
    let is_one_back = matches!(handed_back, Some(Signal::Walked { by: -1, .. }));
    assert!(is_one_back, "{handed_back:?}");

    let on = went();
    TabList.walked(steps(2, 0));
    on.await.expect("went on");
    assert_eq!(entry(), Some(2));
    assert!(handed().is_none(), "the page's own way was the person's");

    follow();
    assert!(TabList.is_loaded_again());
    TAB.set(None);
}

#[wasm_bindgen_test]
fn a_setup_code_leaves_the_address_in_the_entry_the_tab_was_opened_in() {
    let list = history().expect("the page's history");
    let entries = || list.length().expect("a length");
    list.replace_state_with_url(&JsValue::NULL, "", Some("#setup=c0de"))
        .expect("a setup link");
    let opened = entries();

    follow();
    assert_eq!(crate::node::setup_asked().as_deref(), Some("c0de"));

    let left = crate::node::page().location().hash();
    assert_eq!(left.as_deref(), Ok(""));
    assert_eq!((entry(), entries()), (Some(0), opened));
    TAB.set(None);
}
