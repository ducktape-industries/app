//! The phone's pages, sheets and join steps with Korean chosen: none of them holds words left in
//! English. A name, an address and a unit are the same in either language (`AS_IS`).
use super::*;
use ducktape_host::locale::{choose, left_in_english};

const AS_IS: [&str; 22] = [
    "Ducktape",
    "lab",
    "Lab",
    "http",
    "https",
    "duckpond",
    "ducktape",
    "mobile",
    "iPhone",
    "iOS",
    "ada",
    "industries",
    "English",
    "MiB",
    "KiB",
    "stable",
    "dev",
    "phone",
    "Phone",
    "root",
    "test",
    "Test",
];

fn phone_in_korean(
    cx: &mut TestAppContext,
) -> (Entity<Root>, Entity<Stack>, &mut VisualTestContext) {
    cx.update(ducktape_host::ax::natives::serve);
    let (root, stack, cx) = phone(cx);
    cx.update(|_, cx| choose(Some("ko"), cx));
    cx.run_until_parked();
    (root, stack, cx)
}

/// Holds every screen `walk` goes through to words in Korean.
fn all_speak_korean(
    walk: fn(&Entity<Root>, &mut VisualTestContext, screens::Visit<'_>),
    cx: &mut TestAppContext,
) {
    let (root, _, cx) = phone_in_korean(cx);
    let mut found = Vec::new();
    walk(&root, cx, &mut |place, cx| {
        cx.update(ducktape_host::render::draw_frame);
        let left = cx.update(|_, cx| left_in_english(&AS_IS, cx));
        found.extend(left.into_iter().map(|said| format!("{place}: {said}")));
    });
    assert!(found.is_empty(), "{found:#?}");
}

#[gpui_kit::test]
fn every_tab_and_sheet_speaks_korean(cx: &mut TestAppContext) {
    all_speak_korean(screens::tabs_and_sheets, cx);
}

#[gpui_kit::test]
fn a_networks_page_and_its_sheets_speak_korean(cx: &mut TestAppContext) {
    all_speak_korean(screens::a_networks_page_and_its_sheets, cx);
}

#[gpui_kit::test]
fn a_programs_title_row_speaks_korean(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::touch_first_for_test(true);
    all_speak_korean(screens::a_programs_title_row, cx);
    ducktape_host::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn every_join_step_speaks_korean(cx: &mut TestAppContext) {
    all_speak_korean(screens::the_steps_of_joining, cx);
}
