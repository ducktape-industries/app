//! Text leaves a view only for the system sheet, once per press in that view.
use super::*;
use crate::contract::testing::share_text_with;
use crate::runtime::view::{ACTIVATION_EXPIRY, Press};
use view_wire::methods::{Method as _, ShareText};

fn offer(id: u64, text: &str) -> wire::Request {
    wire::Request {
        id,
        kind: ShareText::KIND.into(),
        payload: ShareText::encode_request(&text.to_owned()),
    }
}

#[test]
fn only_a_host_with_a_share_sheet_lists_or_answers_the_method() {
    let mut view = view();
    assert!(!what_it_answers(&mut view).has(ShareText::KIND));
    view.activation = Some(Press::now());
    view.answer(offer(2, "receipt"), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::UNKNOWN_REQUEST)
    );
    share_text_with(|_| panic!("no handoff was asked for"));
    assert!(what_it_answers(&mut view).has(ShareText::KIND));
}

#[test]
fn a_share_needs_a_fresh_press_in_its_own_open_view() {
    share_text_with(|_| panic!("nothing should reach the sheet"));
    let mut first = view();
    let mut other = view();
    first.activation = Some(Press::now());
    other.answer(offer(2, "other"), &None);
    assert_eq!(
        refusal_code(&mut other).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    let expired = ACTIVATION_EXPIRY + Duration::from_secs(1);
    other.activation = Some(Press::at(Instant::now() - expired));
    other.answer(offer(3, "late"), &None);
    assert_eq!(
        refusal_code(&mut other).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    let mut malformed = offer(4, "receipt");
    malformed.payload.pop();
    first.answer(malformed, &None);
    assert_eq!(
        refusal_code(&mut first).as_deref(),
        Some(refusal::MALFORMED_REQUEST)
    );
    first.pane_closed = true;
    first.leaves_its_pane();
    first.answer(offer(5, "gone"), &None);
    assert_eq!(
        refusal_code(&mut first).as_deref(),
        Some(refusal::REQUEST_CLOSED)
    );
    assert!(first.asked_for_its_pane.is_empty());
}

#[test]
fn a_share_hands_over_just_the_string_and_spends_the_press() {
    thread_local! {
        static OFFERED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    share_text_with(|text| OFFERED.with_borrow_mut(|items| items.push(text.to_owned())));
    let mut view = view();
    let press = Press::now();
    view.activation = Some(press.clone());
    let text = "file:///tmp/영수증\0\nTea $3";
    view.answer(offer(2, text), &None);
    let Some(wire::Event::Response {
        id: 2,
        result: Ok(answer),
        done: true,
    }) = view.pending.pop()
    else {
        panic!("expected a single acknowledgement");
    };
    assert_eq!(answer, ShareText::encode_reply(&()));
    assert!(!press.fresh());
    view.answer(offer(3, "again"), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    view.activation = Some(press);
    view.answer(link_request(4, "https://example.org"), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    view.activation = Some(Press::now());
    view.answer(offer(5, "file:///tmp/receipt"), &None);
    assert_eq!(OFFERED.take(), [text, "file:///tmp/receipt"]);
    assert!(view.asked_for_its_pane.is_empty());
}
