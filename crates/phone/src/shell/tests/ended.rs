//! A network that is over: who ended it stands for its tabs and programs, Settings stays, and what was open is a press
//! away and back.
use super::names::is_drawn;
use super::*;
use ducktape_host::backend::{NetworkEnded, RecentEndpoint};
use ducktape_host::session::{KnownState, Link, SessionState, Silence};

const HARBOR: &str = "https://harbor.example";
const SOUTH: &str = "https://south.example";

fn on_harbor(
    ended: bool,
    cx: &mut TestAppContext,
) -> (Entity<Root>, Shared, &mut VisualTestContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&[PROGRAM]), cx)
    });
    let node = |url: &str, network: &str, genesis| RecentEndpoint {
        network: network.into(),
        url: url.into(),
        genesis: Some([genesis; 32]),
        ..Default::default()
    };
    let mut known = KnownState::reached(vec![node(HARBOR, "harbor", 1), node(SOUTH, "south", 2)]);
    let harbor = known
        .networks
        .iter_mut()
        .find(|record| record.network == "harbor");
    harbor.expect("harbor is known").ended = ended.then(|| NetworkEnded {
        by: Some(9),
        name: Some("Nari".into()),
        at: 1_798_731_840_000,
    });
    shared.known.update(cx, |it, cx| it.seed(known, cx));
    stands_with(Link::Away(Silence::Unexplained), &shared, cx);
    (root, shared, cx)
}

fn stands_with(link: Link, shared: &Shared, cx: &mut VisualTestContext) {
    let on_harbor = SessionState {
        connected: true,
        connected_rpc: HARBOR.into(),
        network: "harbor".into(),
        genesis: Some([1; 32]),
        link,
        ..SessionState::default()
    };
    shared
        .session
        .update(cx, |session, cx| session.seed(on_harbor, cx));
    run_out(cx);
}

fn is_on_it(shared: &Shared, cx: &mut VisualTestContext) -> bool {
    shared
        .session
        .read_with(cx, |session, _| session.get().connected)
}

fn page(root: &Entity<Root>, cx: &mut VisualTestContext) -> Page {
    root.read_with(cx, |root, cx| root.page(cx))
}

fn stands(cx: &mut VisualTestContext) -> bool {
    cx.update(ducktape_host::render::draw_frame);
    cx.debug_bounds("ended").is_some()
}

#[gpui_kit::test]
fn a_network_whose_computer_is_only_away_is_not_said_to_have_ended(cx: &mut TestAppContext) {
    let (root, _, cx) = on_harbor(false, cx);
    assert!(!stands(cx));
    assert!(matches!(page(&root, cx), Page::Root(_)));
}

#[gpui_kit::test]
fn who_ended_the_network_stands_for_it_until_the_person_goes_past_and_comes_back(
    cx: &mut TestAppContext,
) {
    let (root, _, cx) = on_harbor(true, cx);
    assert_eq!(page(&root, cx), Page::Ended);
    assert!(stands(cx));
    assert!(is_drawn("harbor has ended", cx));
    assert!(
        cx.debug_bounds("tab/account").is_none(),
        "its tabs are there still"
    );
    assert!(
        !root.update(cx, |root, cx| root.goes_back(cx)),
        "Back leads into it"
    );

    root.update(cx, |root, cx| root.open(PROGRAM, cx));
    run_out(cx);
    assert_eq!(page(&root, cx), Page::Ended, "a link opened over it");

    click("ended/look", cx);
    run_out(cx);
    assert!(
        matches!(page(&root, cx), Page::Program(PROGRAM, _)),
        "what was open is lost"
    );
    assert!(!stands(cx));
    assert!(root.update(cx, |root, cx| root.goes_back(cx)));
    run_out(cx);

    click("home/networks", cx);
    run_out(cx);
    click("networks/https://harbor.example/mark", cx);
    run_out(cx);
    assert_eq!(page(&root, cx), Page::Ended, "no way back to how it ended");
}

#[gpui_kit::test]
fn the_networks_and_settings_are_reached_from_where_one_ended(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_harbor(true, cx);
    click("home/networks", cx);
    run_out(cx);
    click("networks/manage", cx);
    run_out(cx);
    assert_eq!(page(&root, cx), Page::Root(Tab::Account));
    click("tab/home", cx);
    run_out(cx);
    assert_eq!(page(&root, cx), Page::Ended);
    click("ended/another", cx);
    run_out(cx);
    assert_eq!(sheet_up(&root, cx).0, Some(Sheet::Switch));
    root.update(cx, |root, cx| root.close_sheet(cx));
    run_out(cx);
    click("ended/remove", cx);
    run_out(cx);
    assert!(!stands(cx));
    assert!(!is_on_it(&shared, cx));
}

#[gpui_kit::test]
fn one_that_ended_and_still_answers_goes_only_after_the_person_was_asked(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_harbor(true, cx);
    stands_with(Link::Connected, &shared, cx);
    let goes = "Its messages, pages and files go once its computers are off.";
    assert!(stands(cx) && is_drawn(goes, cx));
    click("ended/remove", cx);
    run_out(cx);
    let asked = sheet_up(&root, cx).0;
    assert!(matches!(asked, Some(Sheet::ForgetNetwork(_))), "{asked:?}");
    assert!(is_on_it(&shared, cx), "gone before the answer");
    click("forget/yes", cx);
    run_out(cx);
    assert!(!is_on_it(&shared, cx));
}
