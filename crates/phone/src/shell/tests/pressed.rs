//! What a press on the shell's own rows gives: the address, the key or the link on the clipboard, a value kept or
//! refused, a node asked again, and a tab from its top.
use super::*;
use ducktape_host::backend::{KeySeat, Layout, RecentEndpoint};
use ducktape_host::session::{Link, SessionState, Silence};
use gpui_kit::{ClipboardItem, ClipboardWriteError};

const HERE: &str = "https://north.example";
const BESIDE: &str = "https://second-north.example";
const THERE: &str = "https://south.example";
const KEY: [u8; 32] = [7; 32];
const UNADDRESSED: &str = "https://ab.cd.invalid";
const HERES: &str = "account/network/1";
const THERES: &str = "account/network/0";

fn connected(cx: &mut TestAppContext) -> (Entity<Root>, Shared, &mut VisualTestContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    knows(THERE, 2, &shared, cx);
    knows(BESIDE, 1, &shared, cx);
    knows(HERE, 1, &shared, cx);
    reached(HERE, &shared, cx);
    (root, shared, cx)
}

fn knows(url: &str, genesis: u8, shared: &Shared, cx: &mut VisualTestContext) {
    let node = RecentEndpoint {
        network: format!("net-{genesis}"),
        url: url.into(),
        genesis: Some([genesis; 32]),
        ..Default::default()
    };
    (shared.known).update(cx, |known, cx| known.note(node, None, cx));
}

fn reached(url: &str, shared: &Shared, cx: &mut VisualTestContext) {
    let state = SessionState {
        connected: true,
        connected_rpc: url.into(),
        network: "net-1".into(),
        ..SessionState::default()
    };
    (shared.session).update(cx, |session, cx| session.seed(state, cx));
    run_out(cx);
}

fn refused(shared: &Shared, cx: &mut VisualTestContext) {
    (shared.session).update(cx, |session, cx| {
        let state = SessionState {
            link: Link::Disconnected(Phrase::as_is("node answered 403: forbidden")),
            ..session.get().clone()
        };
        session.seed(state, cx)
    });
    run_out(cx);
}

fn asked_again(id: &'static str, shared: &Shared, cx: &mut VisualTestContext) {
    click(id, cx);
    let link = (shared.session).read_with(cx, |session, _| session.get().link.clone());
    assert_eq!(link, Link::Away(Silence::Unexplained));
    assert!(cx.debug_bounds(id).is_none(), "{id} stayed once pressed");
}

fn said(shared: &Shared, cx: &mut VisualTestContext) -> String {
    english((shared.toast).read_with(cx, |toast, _| toast.standing().clone()))
}

fn passing(shared: &Shared, cx: &mut VisualTestContext) -> String {
    english((shared.toast).read_with(cx, |toast, _| toast.passing().clone()))
}

fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|held| held.text())
}

/// A press on `id`, which leaves `text` on the clipboard and says so.
fn copies(id: &'static str, text: &str, shared: &Shared, cx: &mut VisualTestContext) {
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    let at = cx.debug_bounds(id).expect(id);
    cx.simulate_click(at.center(), gpui_kit::Modifiers::none());
    assert_eq!(copied(cx).as_deref(), Some(text), "{id}");
    assert_eq!(passing(shared, cx), "Copied", "{id}");
    run_out(cx);
}

/// A press in a window too short for its page, which cuts a row at its edge: the audit, which holds every
/// target to a finger's size (AX-129), reads it only [`whole`] again.
fn taps(id: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(id).expect(id);
    cx.simulate_click(at.center(), gpui_kit::Modifiers::none());
    (cx.executor()).advance_clock(std::time::Duration::from_secs(1));
    frames(cx);
}

fn short(cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui_kit::size(px(390.), px(480.)));
    frames(cx);
}

fn whole(cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui_kit::size(px(390.), px(4000.)));
    run_out(cx);
}

#[gpui_kit::test]
fn a_nodes_address_is_copied_from_its_row_or_its_menu(cx: &mut TestAppContext) {
    let (root, shared, cx) = connected(cx);
    click("tab/account", cx);
    click(HERES, cx);
    copies("network/node/https://north.example", HERE, &shared, cx);
    assert_eq!(sheet_up(&root, cx).0, None);
    click("network/node/https://second-north.example", cx);
    copies("node/copy", BESIDE, &shared, cx);
    assert_eq!(sheet_up(&root, cx).0, None, "the menu stayed");
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    click(THERES, cx);
    copies("network/node/https://south.example", THERE, &shared, cx);
}

#[gpui_kit::test]
fn a_copy_the_browser_refuses_is_not_said_to_be_done(cx: &mut TestAppContext) {
    let (_, shared, cx) = connected(cx);
    click("tab/account", cx);
    click(HERES, cx);
    let address = "network/node/https://north.example";
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    let refusal = ClipboardWriteError::Denied("NotAllowedError".into());
    cx.refuse_clipboard_writes(Some(refusal));
    click(address, cx);
    assert_eq!(copied(cx).as_deref(), Some("before"));
    assert_eq!(passing(&shared, cx), "", "it was said to be copied");
    assert!(said(&shared, cx).contains("not copied"));
    cx.refuse_clipboard_writes(None);
    copies(address, HERE, &shared, cx);
    assert_eq!(said(&shared, cx), "", "the refusal stands beside a copy");
}

#[gpui_kit::test]
fn a_node_with_no_address_copies_nothing(cx: &mut TestAppContext) {
    let (_, shared, cx) = connected(cx);
    knows(UNADDRESSED, 1, &shared, cx);
    reached(UNADDRESSED, &shared, cx);
    click("tab/account", cx);
    click(HERES, cx);
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    click("network/node/https://ab.cd.invalid", cx);
    assert_eq!(copied(cx).as_deref(), Some("before"));
}

#[gpui_kit::test]
fn this_phones_key_and_the_version_are_copied_as_shown(cx: &mut TestAppContext) {
    let (_, shared, cx) = connected(cx);
    let hex = noded_client::hex::hex_encode(&KEY);
    let short = design::short_hex(&hex);
    let fingerprint = noded_client::join::fingerprint(&KEY);
    (shared.account).update(cx, |account, cx| {
        let state = AccountState {
            key: KeySeat::Open(hex),
            ..account.get().clone()
        };
        account.seed(state, None, None, cx)
    });
    cx.simulate_resize(gpui_kit::size(px(390.), px(4000.)));
    click("tab/account", cx);
    let shown = format!("key {short} · fingerprint {fingerprint}");
    copies("account/phone", &shown, &shared, cx);
    copies("account/version", &account::version(), &shared, cx);
}

#[gpui_kit::test]
fn program_memory_is_kept_as_the_field_is_left_and_a_wrong_one_stays_refused(
    cx: &mut TestAppContext,
) {
    let (root, shared, cx) = connected(cx);
    click("tab/account", cx);
    let field = root.read_with(cx, |root, _| root.view_memory.clone());
    let leaves = |typed: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.focus(window, cx);
                field.set_value(typed, window, cx);
            })
        });
        run_out(cx);
        cx.update(|window, cx| window.blur(cx));
        run_out(cx);
        let kept = (shared.prefs).read_with(cx, |prefs, _| prefs.get().view_bytes);
        let wrong = root.read_with(cx, |root, _| root.view_memory_refused.is_some());
        (kept, wrong)
    };
    const MIB: u64 = 1 << 20;
    assert_eq!(leaves("512", cx), (Some(512 * MIB), false));
    assert_eq!(leaves("lots", cx), (Some(512 * MIB), true));
    assert_eq!(leaves("", cx), (None, false));
}

/// The app on a phone keeps a log, in the folder answered here.
fn keeps_a_log(root: &Entity<Root>, cx: &mut VisualTestContext) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let log = Box::leak(Box::new(Launches::in_dir(folder.path())));
    root.update(cx, |root, cx| {
        root.app_log = Some(log);
        cx.notify();
    });
    folder
}

#[gpui_kit::test]
fn the_log_on_its_way_takes_no_second_press(cx: &mut TestAppContext) {
    const SHARE: &str = "account/share-log";
    let (root, shared, cx) = connected(cx);
    let _folder = keeps_a_log(&root, cx);
    click("tab/account", cx);
    root.update(cx, |root, cx| {
        root.shares_log = true;
        cx.notify();
    });
    run_out(cx);
    let before = said(&shared, cx);
    click(SHARE, cx);
    assert_eq!(said(&shared, cx), before);
    let full = Some("the disk is full".to_owned());
    root.update(cx, |root, cx| root.log_answered(full, cx));
    run_out(cx);
    assert_eq!(
        said(&shared, cx),
        "The log was not shared: the disk is full"
    );
    let full = said(&shared, cx);
    click(SHARE, cx);
    assert_ne!(said(&shared, cx), full, "the row stayed busy");
}

#[gpui_kit::test]
fn manage_networks_lands_on_the_networks(cx: &mut TestAppContext) {
    let (root, _, cx) = connected(cx);
    let _folder = keeps_a_log(&root, cx);
    short(cx);
    taps("tab/account", cx);
    let top = |cx: &mut VisualTestContext| cx.debug_bounds(THERES).expect("no Workspaces").top();
    let before = top(cx);
    taps("tab/home", cx);
    taps("home/networks", cx);
    taps("networks/manage", cx);
    let lands = top(cx);
    assert!(
        before > px(240.),
        "Workspaces is in sight unasked, at {before}"
    );
    assert!(lands > px(0.) && lands < px(200.), "Workspaces at {lands}");
    whole(cx);
}

#[gpui_kit::test]
fn copy_link_gives_the_place_its_view_shows(cx: &mut TestAppContext) {
    let (root, shared, cx) = connected(cx);
    const CHAIN: &str = "testkit#0a1b2c3d";
    (shared.session).update(cx, |session, cx| {
        let state = SessionState {
            chain: CHAIN.into(),
            ..session.get().clone()
        };
        session.seed(state, cx)
    });
    let instance = root.update(cx, |root, cx| root.open(PROGRAM, cx));
    run_out(cx);
    root.update(cx, |root, cx| root.show(Sheet::Program(PROGRAM), cx));
    run_out(cx);
    let own = ducklink::mint(CHAIN, PROGRAM, &[]).unwrap();
    copies("sheet/copy-link", &own, &shared, cx);
    root.update(cx, |root, cx| {
        root.panes.shows(instance, "agents/17", None);
        root.show(Sheet::Program(PROGRAM), cx);
    });
    run_out(cx);
    copies("sheet/copy-link", &format!("{own}/agents/17"), &shared, cx);
}

#[gpui_kit::test]
fn a_filter_nothing_answers_says_so(cx: &mut TestAppContext) {
    let (root, shared, cx) = connected(cx);
    let network = &shared.net.network;
    ducktape_host::runtime::seat_listed_for_test(network, PROGRAM, "Calendar", false);
    let listed = Roster::listing(&[PROGRAM]);
    (shared.rail).update(cx, |rail, cx| rail.read_off(listed, cx));
    run_out(cx);
    click("tab/home", cx);
    click("home/filter", cx);
    let filter = root.read_with(cx, |root, _| root.search.clone());
    let filters = |typed: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            filter.update(cx, |field, cx| field.set_value(typed, window, cx));
        });
        run_out(cx);
        cx.debug_bounds("home/no-match").is_some()
    };
    assert!(filters("zzz", cx));
    assert!(!filters("", cx));
}

#[gpui_kit::test]
fn a_node_that_refused_is_asked_again_from_its_networks_page(cx: &mut TestAppContext) {
    let (_, shared, cx) = connected(cx);
    click("tab/account", cx);
    click(HERES, cx);
    assert!(cx.debug_bounds("network/again").is_none());
    refused(&shared, cx);
    asked_again("network/again", &shared, cx);
}

#[gpui_kit::test]
fn a_node_that_refused_is_asked_again_from_the_main_view(cx: &mut TestAppContext) {
    let (_, shared, cx) = connected(cx);
    sidebar_with_places(&shared, "phone-main-refused", cx);
    run_out(cx);
    assert!(cx.debug_bounds("home/again").is_none());
    refused(&shared, cx);
    asked_again("home/again", &shared, cx);
}

#[gpui_kit::test]
fn the_alert_of_another_networks_link_leads_to_adding_it(cx: &mut TestAppContext) {
    let (root, _, cx) = connected(cx);
    let (title, line) = (
        Phrase::as_is("Another workspace"),
        Phrase::as_is("Add far."),
    );
    root.update(cx, |root, cx| root.alert(title, line, cx));
    run_out(cx);
    click("alert/add", cx);
    assert!(root.read_with(cx, |root, _| root.alert.is_none()));
    assert_eq!(sheet_up(&root, cx).0, Some(Sheet::Switch));
}

#[gpui_kit::test]
fn a_phone_that_only_reads_offers_no_network_to_add_or_manage(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::reads_only_for_test;
    let (root, _, cx) = connected(cx);
    let shown = |id: &'static str, cx: &mut VisualTestContext| cx.debug_bounds(id).is_some();
    for reads_only in [false, true] {
        reads_only_for_test(reads_only);
        let (title, line) = (Phrase::as_is("Another workspace"), Phrase::as_is("Far."));
        root.update(cx, |root, cx| root.alert(title, line, cx));
        run_out(cx);
        assert_eq!(shown("alert/add", cx), !reads_only);
        click("alert/ok", cx);
        taps("tab/account", cx);
        assert_eq!(shown("account/add-network", cx), !reads_only);
        taps("tab/home", cx);
        taps("home/networks", cx);
        assert!(shown("networks", cx));
        for offered in ["networks/add", "networks/manage"] {
            assert_eq!(shown(offered, cx), !reads_only, "{offered}");
        }
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
    }
    reads_only_for_test(false);
}

#[gpui_kit::test]
fn a_tab_pressed_shows_its_page_from_its_top(cx: &mut TestAppContext) {
    let (root, _, cx) = connected(cx);
    short(cx);
    taps("tab/account", cx);
    let scroll = root.read_with(cx, |root, _| root.settings_scroll.clone());
    scroll.set_offset(point(px(0.), px(-200.)));
    root.update(cx, |_, cx| cx.notify());
    frames(cx);
    assert_eq!(scroll.offset().y, px(-200.));
    taps("tab/account", cx);
    assert_eq!(scroll.offset().y, px(0.));
    whole(cx);
}

#[gpui_kit::test]
fn a_key_left_with_no_account_finds_the_way_to_one_and_back(cx: &mut TestAppContext) {
    const SET_UP: &str = "account/set-up";
    let (root, shared, cx) = connected(cx);
    let holds = |account: Option<(u64, String)>, cx: &mut VisualTestContext| {
        let state = AccountState {
            key: KeySeat::Open(noded_client::hex::hex_encode(&KEY)),
            account: Some(account),
            ..Default::default()
        };
        (shared.account).update(cx, |it, cx| it.seed(state, None, None, cx));
        run_out(cx);
    };
    let shows = |cx: &mut VisualTestContext| {
        (shared.screen).read_with(cx, |screen, _| join::step(*screen.get()))
    };
    (shared.prefs).update(cx, |prefs, cx| prefs.set_layout(Layout::Sidebar, cx));
    (shared.screen).update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    whole(cx);
    click("tab/account", cx);
    holds(Some((9, "ada".into())), cx);
    assert!(cx.debug_bounds(SET_UP).is_none());
    holds(None, cx);
    click(SET_UP, cx);
    assert_eq!(shows(cx), Some(join::Step::Name));
    click("back", cx);
    assert_eq!(shows(cx), None, "Back left the network");
    assert_eq!(
        root.read_with(cx, |root, cx| root.page(cx)),
        Page::Root(Tab::Account)
    );
    let connected = (shared.session).read_with(cx, |session, _| session.get().connected);
    assert!(connected);
}

#[gpui_kit::test]
fn a_views_way_to_an_account_is_the_form_and_back_shows_that_view_again(cx: &mut TestAppContext) {
    let (root, shared, cx) = connected(cx);
    let without_an_account = AccountState {
        key: KeySeat::Open(noded_client::hex::hex_encode(&KEY)),
        account: Some(None),
        ..Default::default()
    };
    (shared.prefs).update(cx, |prefs, cx| prefs.set_layout(Layout::Sidebar, cx));
    (shared.screen).update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    (shared.account).update(cx, |it, cx| it.seed(without_an_account, None, None, cx));
    root.update(cx, |root, cx| _ = root.open(PROGRAM, cx));
    whole(cx);
    let page = |cx: &mut VisualTestContext| root.read_with(cx, |root, cx| root.page(cx));
    let step = |cx: &mut VisualTestContext| {
        (shared.screen).read_with(cx, |screen, _| join::step(*screen.get()))
    };
    let the_view = page(cx);
    let asked = SeatsEvent::Show(PROGRAM, 0, view_wire::methods::Place::Account);
    cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
    run_out(cx);
    assert_eq!(step(cx), Some(join::Step::Name));
    click("back", cx);
    assert_eq!(step(cx), None, "Back left the network");
    assert_eq!(page(cx), the_view);
    assert_ne!(the_view, Page::Root(Tab::Account));
}

#[gpui_kit::test]
fn what_runs_the_views_hears_each_press_on_a_page_on_the_bar_and_over_a_sheet(
    cx: &mut TestAppContext,
) {
    use ducktape_host::contract::{Here, testing::told_of_a_person};
    let (root, _, cx) = connected(cx);
    let pressed_at = |at: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut VisualTestContext| {
        told_of_a_person();
        cx.simulate_click(at, gpui_kit::Modifiers::none());
        run_out(cx);
        told_of_a_person()
    };
    let middle = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(ducktape_host::render::draw_frame);
        cx.debug_bounds(id).expect("on the screen").center()
    };
    let page = point(px(200.), px(300.));
    assert_eq!(pressed_at(page, cx), [Here::Pressed]);
    let tab = middle("tab/account", cx);
    assert_eq!(pressed_at(tab, cx), [Here::Pressed]);
    root.update(cx, |root, cx| root.show(Sheet::Switch, cx));
    run_out(cx);
    assert_eq!(pressed_at(page, cx), [Here::Pressed]);
}
