//! What a network's views call themselves, their groups and their places, read in the language of whoever holds the phone.
use super::pages::lists;
use super::*;
use ducktape_host::locale::choose;
use ducktape_host::runtime::{says_for_test, seat_started_for_test, slot, slug};
use ducktape_host::session::SessionState;

fn seat_files(shared: &Shared, program: &'static str) {
    let says = says_for_test(&[
        ("Files", "파일"),
        ("Storage", "보관함"),
        ("Monitor", "모니터링"),
    ]);
    let lines = [
        ("name", "Files"),
        ("description", "Storage"),
        ("group", "Monitor"),
        ("says", says.as_str()),
    ];
    seat_started_for_test(&shared.net.network, program, &lines);
}

pub(super) fn is_drawn(words: &str, cx: &mut VisualTestContext) -> bool {
    cx.update(ducktape_host::render::refresh_and_draw);
    cx.update(|window, _| {
        window
            .painted_words()
            .any(|(painted, _)| **painted == *words)
    })
}

fn reads(english: &str, korean: &str, cx: &mut VisualTestContext) {
    for (language, own, other) in [("ko", korean, english), ("en", english, korean)] {
        cx.update(|_, cx| choose(Some(language), cx));
        run_out(cx);
        assert!(is_drawn(own, cx), "{own} is not drawn in {language}");
        assert!(!is_drawn(other, cx), "{other} is drawn in {language}");
    }
}

#[gpui_kit::test]
fn a_view_and_its_group_are_named_in_the_readers_language(cx: &mut TestAppContext) {
    const PROGRAM: &str = "phone-names-files";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    seat_files(&shared, PROGRAM);
    lists(&shared, &[PROGRAM], cx);
    reads("Monitor", "모니터링", cx);
    click(format!("home/group/{}", slug("Monitor")).leak(), cx);
    reads("Monitor", "모니터링", cx);
    reads("Files", "파일", cx);
    root.update(cx, |root, cx| root.show_about(PROGRAM, cx));
    run_out(cx);
    reads("Files", "파일", cx);
    reads("Storage", "보관함", cx);
}

#[gpui_kit::test]
fn the_docks_places_are_named_in_the_readers_language(cx: &mut TestAppContext) {
    const PROGRAM: &str = "phone-names-places";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let says = says_for_test(&[("Sidebar", "사이드바"), ("Desk", "데스크")]);
    let sidebar = [
        ("name", "Sidebar"),
        ("places", "desk icons/house.svg Desk,"),
        ("says", says.as_str()),
    ];
    seat_started_for_test(&shared.net.network, PROGRAM, &sidebar);
    sidebar_role(&shared, PROGRAM, cx);
    reads("Desk", "데스크", cx);
}

#[gpui_kit::test]
fn the_rows_a_view_puts_in_settings_are_named_in_the_readers_language(cx: &mut TestAppContext) {
    const PROGRAM: &str = "phone-names-rows";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    seed_found(&shared, None, false, cx);
    let says = says_for_test(&[("Backups", "백업"), ("What is kept", "보관하는 것")]);
    let rows =
        r#"[{"menu":"account","icon":"icons/a.svg","name":"Backups","about":"What is kept"}]"#;
    let lines = [("name", "Keeper"), ("menus", rows), ("says", says.as_str())];
    seat_started_for_test(&shared.net.network, PROGRAM, &lines);
    lists(&shared, &[PROGRAM], cx);
    click("tab/account", cx);
    reads("Backups", "백업", cx);
    reads("What is kept", "보관하는 것", cx);
}

#[gpui_kit::test]
fn the_main_view_is_told_the_names_again_when_the_language_changes(cx: &mut TestAppContext) {
    const PROGRAM: &str = "phone-names-told";
    const CHAIN: &str = "phone-names#1";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    shared.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            chain: CHAIN.into(),
            ..SessionState::default()
        };
        session.seed(state, cx);
    });
    seat_files(&shared, PROGRAM);
    lists(&shared, &[PROGRAM], cx);
    for (language, name, group) in [("ko", "파일", Some("모니터링")), ("en", "Files", None)] {
        cx.update(|_, cx| choose(Some(language), cx));
        run_out(cx);
        let rows = slot::rail_for_test(CHAIN).rows;
        let told = rows.iter().map(|row| {
            let known_by = row.group.as_deref();
            (row.label.as_str(), known_by, row.group_said.as_deref())
        });
        let told: Vec<_> = told.collect();
        assert_eq!(told, [(name, Some("Monitor"), group)], "{language}");
    }
}
