//! The windows, moved by their methods (windows.rs), and what the app-wide
//! entities around them do on their own: a toast's clock, a pref's write,
//! the theme's sync, the network left.
use super::tests::{
    active, desk_of, entities, notifies, programs, the_platform_reports_the_size_it_gave,
};
use super::{Entities, KeyStep, Overlay, SessionState, Windows};
use crate::runtime::WindowKey;
use crate::shell::WindowKind;
use crate::ui::layout::Content;
use ducktape_host::contract::testing::{TestHost, host_for_test, windows_asked_for_test};
use ducktape_host::locale::{InEach, Phrase};
use ducktape_host::session::Approving;
use gpui_kit::{AppContext as _, Bounds, TestAppContext, VisualTestContext, point, px, size};

const DESK: (f32, f32) = (1280., 764.);

fn english(said: &Phrase) -> String {
    said.english().to_string()
}

/// The app's entities with a console open on a measured desk showing
/// "chat", its OS window on the test platform; a window that closes is
/// forgotten, as `launch::run` wires it.
fn console(cx: &mut TestAppContext) -> (Entities, WindowKey) {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let key = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    desk_of(&app, key, cx).update(cx, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
    });
    (app, key)
}

fn window_count(app: &Entities, cx: &TestAppContext) -> usize {
    app.windows
        .read_with(cx, |windows, _| windows.handles().len())
}

fn size_of(
    app: &Entities,
    key: WindowKey,
    cx: &mut TestAppContext,
) -> gpui_kit::Size<gpui_kit::Pixels> {
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.bounds().size))
        .expect("an open window")
}

/// The one window that is not the console.
fn popped(app: &Entities, console: WindowKey, cx: &TestAppContext) -> WindowKey {
    app.windows.read_with(cx, |windows, _| {
        *windows
            .by_window()
            .keys()
            .find(|key| **key != console)
            .expect("a window of its own")
    })
}

fn listed(app: &Entities, programs: &[&str], cx: &mut TestAppContext) {
    let roster = crate::runtime::Roster::listing(programs);
    app.rail.update(cx, |rail, cx| rail.read_off(roster, cx));
}

/// The route waiting for the seat of window `key`'s pane showing `program`,
/// taken; none while no pane shows it.
fn routed(
    app: &Entities,
    key: WindowKey,
    program: &'static str,
    cx: &TestAppContext,
) -> Option<String> {
    let layout = desk_of(app, key, cx).read_with(cx, |desk, _| desk.get().clone());
    let pane = layout
        .panes
        .iter()
        .find(|pane| pane.program() == Some(program))?;
    crate::runtime::take_route(&app.net.network, program, pane.instance)
}

/// A view picked from ⌘K or a menu opens as a bar click does: the focused
/// window keeps its program, and the pick is the program in front.
#[gpui_kit::test]
fn a_picked_view_opens_beside_the_focused_one(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    let pick = |program, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.select_view(program, &windows.home().clone(), cx)
        })
    };
    pick("files", cx);
    assert_eq!(programs(&app, key, cx), ["chat", "files"]);
    assert_eq!(active(&app, cx), Some("files"));
    pick("chat", cx);
    assert_eq!(
        programs(&app, key, cx),
        ["chat", "files"],
        "the window it is in"
    );
    assert_eq!(active(&app, cx), Some("chat"));
    // a desk of many windows opens one more of its own
    let desk = desk_of(&app, key, cx);
    for _ in 0..16 {
        desk.update(cx, |desk, cx| desk.another("files", cx));
    }
    let before = desk.read_with(cx, |desk, _| desk.get().panes.len());
    pick("calendar", cx);
    assert_eq!(
        desk.read_with(cx, |desk, _| desk.get().program_shown()),
        Some("calendar")
    );
    assert_eq!(
        desk.read_with(cx, |desk, _| desk.get().panes.len()),
        before + 1
    );
}

fn brought_to_the_front(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
        .expect("its window");
    cx.run_until_parked();
    let front = app.windows.read_with(cx, |windows, _| windows.front());
    assert_eq!(front, Some(key));
}

/// What a person puts back on the desk is seen there, not behind the window that stood next.
#[gpui_kit::test]
fn a_pane_put_back_brings_the_console_to_the_front(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.another("files", cx));
    let out = app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, 1, None, None, cx)
    });
    let next = app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, 0, None, None, cx)
    });
    cx.run_until_parked();
    brought_to_the_front(&app, next.expect("another window"), cx);
    app.windows
        .update(cx, |windows, cx| windows.pop_in(out.expect("a window"), cx));
    cx.run_until_parked();
    let front = app.windows.read_with(cx, |windows, _| windows.front());
    assert_eq!(front, Some(console));
}

/// A pane popped out keeps its instance (its view) in a window of its
/// own; popped back in, it lands on the desk and its window goes.
#[gpui_kit::test]
fn pop_out_and_back_in_keep_the_pane(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.another("files", cx));
    let files = desk.read_with(cx, |desk, _| desk.get().panes[1].instance);
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, 1, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat"]);
    let popped_key = popped(&app, console, cx);
    assert_eq!(window_count(&app, cx), 2, "the pop-out's window opened");
    assert_eq!(
        programs(&app, popped_key, cx),
        ["files"],
        "the pane is in its own window"
    );
    let popped_desk = desk_of(&app, popped_key, cx);
    assert_eq!(
        popped_desk.read_with(cx, |desk, _| desk.get().panes[0].instance),
        files
    );
    app.windows
        .update(cx, |windows, cx| windows.pop_in(popped_key, cx));
    cx.run_until_parked();
    assert_eq!(
        desk.read_with(cx, |desk, _| desk.get().panes[1].instance),
        files
    );
    assert!(
        app.windows
            .read_with(cx, |windows, _| windows.own(popped_key).is_none()),
        "the pop-out's window is still listed"
    );
    assert_eq!(window_count(&app, cx), 1);
    // an empty window has no view to carry out
    desk.update(cx, |desk, cx| desk.another(Content::Empty, cx));
    let focused = desk.read_with(cx, |desk, _| desk.get().focused());
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, focused, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 1);
    assert_eq!(
        programs(&app, console, cx),
        ["chat", "files", Content::Empty.word()]
    );
}

/// The AX door names a window for its life: the console closing renames
/// no other window, and the console opening after it is "console" again.
#[gpui_kit::test]
fn a_window_keeps_its_door_name(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.another("files", cx));
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, 1, None, None, cx)
    });
    cx.run_until_parked();
    let popped_key = popped(&app, console, cx);
    let names = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows
                .served()
                .into_iter()
                .map(|(name, key, _)| (key, name))
                .collect::<Vec<_>>()
        })
    };
    let before = names(cx);
    assert_eq!(before.len(), 2);
    assert_eq!(before[0], (console, "console".to_owned()));
    let popped_name = before[1].1.clone();
    assert_ne!(popped_name, "console");
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&console]);
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        names(cx),
        [(popped_key, popped_name.clone())],
        "the pop-out kept its name"
    );
    app.windows
        .update(cx, |windows, cx| windows.raise_console(cx));
    cx.run_until_parked();
    let reopened = app
        .windows
        .read_with(cx, |windows, _| windows.console())
        .expect("a console");
    assert_eq!(
        names(cx),
        [(popped_key, popped_name), (reopened, "console".to_owned())]
    );
}

/// A link, read against the chain in hand: on this chain the seat opens
/// and its view is handed the route; the link of another chain this computer
/// keeps, pressed while the one in front is still connecting, opens the seat,
/// routes nothing, and says why; a view nobody lists opens nothing.
#[gpui_kit::test]
fn a_link_opens_the_seat_and_a_bad_one_toasts(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    app.session.update(cx, |session, cx| {
        let mut state = SessionState::booted(&ducktape_host::session::KnownState::load());
        state.chain = "testkit#0a1b2c3d".into();
        state.connecting = true;
        session.seed(state, cx);
    });
    let mut genesis = [0; 32];
    genesis[..4].copy_from_slice(&[0x0a, 0x1b, 0x2c, 0x3d]);
    let kept = super::KnownState::reached(vec![crate::backend::RecentEndpoint {
        url: "http://127.0.0.1:4".into(),
        network: "othernet".into(),
        genesis: Some(genesis),
        ..crate::backend::RecentEndpoint::default()
    }]);
    app.known.update(cx, |known, cx| known.seed(kept, cx));
    listed(&app, &["link-test-here", "link-test-away"], cx);
    let toast = |cx: &TestAppContext| {
        app.toast
            .read_with(cx, |toast, _| english(toast.standing()))
    };
    let open = |link: &str, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_link(&windows.home().clone(), link, None, cx)
        })
    };
    open("duck://testkit-0a1b2c3d/link-test-here/tx/00ff", cx);
    assert_eq!(active(&app, cx), Some("link-test-here"));
    assert_eq!(programs(&app, key, cx), ["chat", "link-test-here"]);
    assert!(toast(cx).is_empty(), "the view coming forward says it");
    assert_eq!(
        routed(&app, key, "link-test-here", cx).as_deref(),
        Some("tx/00ff"),
        "the pane the link opened was not handed its route"
    );
    // another chain's link opens the seat, routes nothing, and says why
    open("duck://othernet-0a1b2c3d/link-test-away/tx/00ff", cx);
    assert_eq!(active(&app, cx), Some("link-test-away"));
    assert_eq!(routed(&app, key, "link-test-away", cx), None);
    assert!(toast(cx).contains("othernet"), "{:?}", toast(cx));
    // a view nobody lists opens nothing
    app.toast.update(cx, |toast, cx| toast.dismiss(cx));
    open("duck://testkit-0a1b2c3d/link-test-nowhere/x", cx);
    assert_eq!(active(&app, cx), Some("link-test-away"));
    assert!(toast(cx).contains("Link test nowhere"), "{:?}", toast(cx));
    assert_eq!(
        programs(&app, key, cx),
        ["chat", "link-test-here", "link-test-away"]
    );
}

#[gpui_kit::test]
fn an_https_link_opens_in_the_system_browser_once_the_desk_is_up(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    let handed = vec!["--flag".to_string(), "https://example.com/held".to_string()];
    app.windows
        .update(cx, |windows, cx| windows.hold_links(handed, cx));
    cx.run_until_parked();
    assert_eq!(
        cx.opened_url(),
        None,
        "handed on before the views were read"
    );
    listed(&app, &["browser", "chat"], cx);
    cx.run_until_parked();
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/held"));
    app.windows.update(cx, |windows, cx| {
        windows.open_link(
            &windows.home().clone(),
            "https://example.com/a?b=1",
            None,
            cx,
        )
    });
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.com/a?b=1")
    );
    assert_eq!(routed(&app, key, "browser", cx), None);
}

#[gpui_kit::test]
fn an_invite_the_system_opens_goes_to_add_a_network(cx: &mut TestAppContext) {
    adds_a_network(cx, |windows, invite, cx| {
        windows.hold_links(vec![invite.into()], cx)
    });
}

#[gpui_kit::test]
fn an_invite_pressed_in_a_view_goes_to_add_a_network(cx: &mut TestAppContext) {
    adds_a_network(cx, |windows, invite, cx| {
        windows.open_link(&windows.home().clone(), invite, None, cx)
    });
}

fn adds_a_network(
    cx: &mut TestAppContext,
    opened: impl FnOnce(&mut super::Windows, &str, &mut gpui_kit::Context<super::Windows>),
) {
    let (app, _) = console(cx);
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    listed(&app, &["browser", "chat"], cx);
    let broken = "duck://#AB";
    app.windows
        .update(cx, |windows, cx| opened(windows, broken, cx));
    cx.run_until_parked();
    assert_eq!(cx.opened_url(), None);
    let added = (app.windows).read_with(cx, |windows, _| windows.home().session.clone());
    assert!(added != app.session, "the network in hand was given it");
    let state = added.read_with(cx, |session, _| session.get().clone());
    assert_eq!(state.endpoint, broken);
    assert!(!state.endpoint_error.is_empty(), "nothing says why");
}

const TO_A_PAGE_ELSEWHERE: &str = "duck://othernet-0a1b2c3d/chat/room/9";

#[gpui_kit::test]
fn a_link_the_system_opens_into_a_network_not_kept_opens_that_network_first(
    cx: &mut TestAppContext,
) {
    opens_the_other_network_first(cx, |windows, cx| {
        windows.hold_links(vec![TO_A_PAGE_ELSEWHERE.into()], cx)
    });
}

#[gpui_kit::test]
fn a_link_pressed_in_a_view_into_a_network_not_kept_opens_that_network_first(
    cx: &mut TestAppContext,
) {
    opens_the_other_network_first(cx, |windows, cx| {
        windows.open_link(&windows.home().clone(), TO_A_PAGE_ELSEWHERE, None, cx)
    });
}

fn opens_the_other_network_first(
    cx: &mut TestAppContext,
    press: impl FnOnce(&mut super::Windows, &mut gpui_kit::Context<super::Windows>),
) {
    cx.executor().allow_parking();
    let (app, _) = console(cx);
    app.session.update(cx, |session, cx| {
        let here = SessionState {
            connected: true,
            chain: "testkit#0a1b2c3d".into(),
            ..SessionState::default()
        };
        session.seed(here, cx)
    });
    listed(&app, &["chat"], cx);
    (app.screen).update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.windows.update(cx, press);
    cx.run_until_parked();
    let added = (app.windows).read_with(cx, |windows, _| windows.home().clone());
    assert!(added.session != app.session, "the network in hand was left");
    let state = (added.session).read_with(cx, |session, _| session.get().clone());
    assert_eq!(state.endpoint, "duck://othernet-0a1b2c3d");
    assert_eq!(state.reaching, "https://othernet-0a1b2c3d.invalid");

    added.session.update(cx, |session, cx| {
        let landed = SessionState {
            connected: true,
            chain: "othernet#0a1b2c3d".into(),
            ..SessionState::default()
        };
        session.seed(landed, cx)
    });
    added.rail.update(cx, |rail, cx| {
        rail.read_off(crate::runtime::Roster::listing(&["chat"]), cx)
    });
    cx.run_until_parked();
    let routed = |cx: &TestAppContext| {
        let console = app.windows.read_with(cx, |windows, _| windows.console());
        let desk = desk_of(&app, console.expect("a window"), cx);
        let layout = desk.read_with(cx, |desk, _| desk.get().clone());
        let mut panes = layout.panes.iter();
        let pane = panes.find(|pane| pane.program() == Some("chat"))?;
        crate::runtime::take_route(&added.network, "chat", pane.instance)
    };
    assert_eq!(routed(cx), None, "the link opened before the person was in");
    (added.screen).update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    assert_eq!(routed(cx).as_deref(), Some("room/9"));
}

#[gpui_kit::test]
fn the_update_notice_opens_settings_on_updates(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    let token = "mako-banner-7";
    let clicked =
        super::windows::Posted::Banner(crate::runtime::notify::Opened::Updates, Some(token.into()));
    app.windows
        .update(cx, |windows, cx| windows.posted(clicked, cx));
    cx.run_until_parked();
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(super::SettingsPage::Updates))
    );
    let activated = crate::shell::windows::ACTIVATED.with_borrow(|told| told.clone());
    assert_eq!(
        activated.last().map(|(_, told)| told.as_deref()),
        Some(Some(token)),
        "the console came forward with the click's token"
    );
}

/// The updater's notice put into the centre (its row, then `UpdatesMoved`
/// as its reading moves): the bell's count follows, and the row picked
/// opens Settings in its own window, on its Updates page, as its banner does.
#[gpui_kit::test]
fn an_update_notices_row_reaches_the_bell_and_opens_updates(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    let unread = |cx: &mut TestAppContext| app.notifications.read_with(cx, |it, _| it.unread());
    let before = unread(cx);
    app.notifications.read_with(cx, |notifications, _| {
        let at = crate::runtime::notify::wall();
        notifications.center().lock().post_host(
            Phrase::as_is("Ducktape 0.2.0 is ready."),
            Phrase::as_is("Restart to update."),
            "update",
            at,
        )
    });
    app.windows.update(cx, |windows, cx| {
        windows.posted(super::windows::Posted::UpdatesMoved, cx)
    });
    assert_eq!(unread(cx), before + 1, "the bell's count stayed");
    let row = app.notifications.read_with(cx, |notifications, _| {
        notifications
            .rows_where(|entry| entry.tag == "update")
            .into_iter()
            .next()
            .unwrap()
    });
    app.windows.update(cx, |windows, cx| {
        windows.open_notice(&windows.home().clone(), &row, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(super::SettingsPage::Updates))
    );
}

#[gpui_kit::test]
fn an_only_keys_notice_opens_backing_the_account_up(cx: &mut TestAppContext) {
    use crate::runtime::notify::Entry;
    use ducktape_host::session::{AccountEvent, Screen};
    let (app, _) = console(cx);
    let told = |may_go: bool, cx: &mut TestAppContext| {
        (app.account).update(cx, |_, cx| cx.emit(AccountEvent::OnlyKeyMayGo(may_go)));
        cx.run_until_parked();
        let only_key = |entry: &Entry| entry.tag.starts_with("only-key/");
        (app.notifications).read_with(cx, |notifications, _| notifications.rows_where(only_key))
    };
    let advises = |cx: &mut TestAppContext| {
        (app.screen).read_with(cx, |screen, _| matches!(screen.get(), Screen::Phrase))
    };
    let rows = told(true, cx);
    assert_eq!(rows.len(), 1);
    let open = |cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_notice(&windows.home().clone(), &rows[0], None, None, cx)
        });
        cx.run_until_parked();
    };
    let words = |cx: &mut TestAppContext| {
        (app.account).read_with(cx, |account, _| {
            account.phrase().map(|phrase| phrase.as_str().to_owned())
        })
    };
    open(cx);
    assert!(!advises(cx), "before the account here is known");
    (app.account).update(cx, |account, cx| {
        account.resolved("", "", Some((7, "ada".into())), cx)
    });
    assert!(advises(cx));
    (app.account).update(cx, |account, cx| account.phrase_close(cx));
    open(cx);
    assert!(advises(cx), "opened once alone");
    assert_eq!(words(cx), None, "shown before they were asked for");
    (app.account).update(cx, |account, cx| {
        account.recovery_words_show(cx);
        let words = account.phrase().cloned().expect("on the page");
        account.recovery_key_added(&words, Ok(()), cx);
    });
    let shown = words(cx);
    assert!(shown.is_some());
    open(cx);
    assert_eq!(words(cx), shown, "the words on the paper were replaced");
    (app.account).update(cx, |account, cx| account.phrase_close(cx));
    assert!(!advises(cx), "no way out of the words");
    assert!(told(false, cx).is_empty());
}

#[gpui_kit::test]
fn what_a_founder_is_owed_opens_from_its_notice(cx: &mut TestAppContext) {
    use crate::runtime::notify::{Entry, wall};
    use ducktape_host::session::{Arrived, Screen};
    use std::sync::Arc;
    let (app, _) = console(cx);
    let arrived = Arrived {
        network: "pond".to_owned(),
        node: None,
    };
    app.net.founding.update(cx, |_, cx| cx.emit(arrived));
    let key = "node-key/pond//nodes/pond/identity.key";
    app.common
        .center
        .lock()
        .post_host(Phrase::as_is("Copy it"), Phrase::default(), key, wall());
    cx.run_until_parked();
    let open = |of: &str, on: &str, cx: &mut TestAppContext| {
        let tagged = |entry: &&Arc<Entry>| entry.tag.starts_with(of);
        let rows: Vec<_> = {
            let center = app.common.center.lock();
            center.entries(on).filter(tagged).cloned().collect()
        };
        assert_eq!(rows.len(), 1, "{of}");
        app.windows.update(cx, |windows, cx| {
            windows.open_notice(&windows.home().clone(), &rows[0], None, None, cx)
        });
        cx.run_until_parked();
    };
    assert!(!cx.did_prompt_for_new_path());
    open("node-key/", "pond#0b0b0b0b", cx);
    assert!(cx.did_prompt_for_new_path(), "nowhere asked for the copy");
    (app.account).update(cx, |account, cx| {
        account.resolved("", "", Some((7, "ada".into())), cx)
    });
    open("founder-key/", "", cx);
    let shown = (app.screen).read_with(cx, |screen, _| *screen.get());
    assert_eq!(shown, Screen::Phrase);
}

#[gpui_kit::test]
fn a_new_item_opens_on_the_desk_even_with_its_program_at_root_in_a_pop_out(
    cx: &mut TestAppContext,
) {
    const PROGRAM: &str = "root-apart";
    let (app, console) = console(cx);
    crate::runtime::seat_reading_for_test(&app.net.network, PROGRAM, false);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    let (index, root) = desk.update(cx, |desk, cx| {
        desk.another(PROGRAM, cx);
        (
            desk.get().focused(),
            desk.get().front_pane().unwrap().instance,
        )
    });
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, index, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat"]);
    app.windows.update(cx, |windows, cx| {
        windows.open_link(
            &windows.home().clone(),
            &format!("duck://{PROGRAM}/new"),
            None,
            cx,
        )
    });
    assert_eq!(programs(&app, console, cx), ["chat", PROGRAM]);
    assert_eq!(routed(&app, console, PROGRAM, cx).as_deref(), Some("new"));
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, root),
        None
    );
}

/// Two windows of one program: a link from outside them (a notice,
/// Spotlight, the OS) goes to the one `open_program` brings forward and
/// to no other; with the program only in a pop-out, to the pop-out it
/// raises, and the desk opens nothing.
#[gpui_kit::test]
fn an_outside_link_reaches_only_the_window_it_brings_forward(cx: &mut TestAppContext) {
    const PROGRAM: &str = "two-window-link";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| {
        desk.another(PROGRAM, cx);
        desk.another(PROGRAM, cx);
    });
    let open = |cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_link(
                &windows.home().clone(),
                &format!("duck://{PROGRAM}/room/9"),
                None,
                cx,
            )
        })
    };
    open(cx);
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let forward = layout.panes[layout.focused()].instance;
    let other = layout
        .panes
        .iter()
        .find(|pane| pane.program() == Some(PROGRAM) && pane.instance != forward)
        .expect("two windows of the program")
        .instance;
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, forward).as_deref(),
        Some("room/9")
    );
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, other),
        None,
        "the window left behind was handed the route too"
    );
    // the program in a pop-out only
    let at = |instance, cx: &TestAppContext| {
        let layout = desk.read_with(cx, |desk, _| desk.get().clone());
        layout
            .panes
            .iter()
            .position(|pane| pane.instance == instance)
    };
    let index = at(other, cx).unwrap();
    desk.update(cx, |desk, cx| _ = desk.close(index, cx));
    let index = at(forward, cx).unwrap();
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, index, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat"]);
    open(cx);
    assert_eq!(
        programs(&app, console, cx),
        ["chat"],
        "the desk opened it again"
    );
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, forward).as_deref(),
        Some("room/9"),
        "the pop-out was not handed the route"
    );
    app.windows.update(cx, |windows, cx| {
        windows.open_link(
            &windows.home().clone(),
            &format!("duck://{PROGRAM}/room/10"),
            None,
            cx,
        )
    });
    assert_eq!(programs(&app, console, cx), ["chat", PROGRAM]);
    assert_eq!(
        routed(&app, console, PROGRAM, cx).as_deref(),
        Some("room/10")
    );
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, forward),
        None
    );
}

#[gpui_kit::test]
fn a_route_is_the_item_before_and_after_a_view_without_an_item_reader_starts(
    cx: &mut TestAppContext,
) {
    const PROGRAM: &str = "without-an-item-reader";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let open = |route: &str, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_link(
                &windows.home().clone(),
                &format!("duck://{PROGRAM}/{route}"),
                None,
                cx,
            )
        });
        cx.run_until_parked();
    };
    let desk = desk_of(&app, console, cx);
    let front = |cx: &TestAppContext| {
        desk.read_with(cx, |desk, _| desk.get().front_pane().unwrap().clone())
    };
    open("first", cx);
    let first = front(cx).instance;
    open("second", cx);
    open("first", cx);
    assert_eq!(front(cx).instance, first);
    assert_eq!(programs(&app, console, cx), ["chat", PROGRAM, PROGRAM]);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 320);
    open("third", cx);
    assert!(front(cx).holds(PROGRAM, "third"));
    open("first", cx);
    assert_eq!(front(cx).instance, first);
    assert_eq!(
        programs(&app, console, cx),
        ["chat", PROGRAM, PROGRAM, PROGRAM]
    );
}

#[gpui_kit::test]
fn a_link_window_opens_a_window_of_its_own_and_the_same_link_raises_it(cx: &mut TestAppContext) {
    const PROGRAM: &str = "window-link-test";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let open = |link: &str, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_link_window(&windows.home().clone(), link, None, cx)
        });
        cx.run_until_parked();
    };
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let room = format!("duck://{PROGRAM}/room/9");
    open(&room, cx);
    assert_eq!(window_count(&app, cx), 2, "the link's window did not open");
    assert_eq!(programs(&app, console, cx), ["chat"], "the desk opened it");
    let first = popped(&app, console, cx);
    assert_eq!(programs(&app, first, cx), [PROGRAM]);
    assert_eq!(active(&app, cx), Some(PROGRAM));
    assert_eq!(routed(&app, first, PROGRAM, cx).as_deref(), Some("room/9"));
    open(&room, cx);
    assert_eq!(
        window_count(&app, cx),
        2,
        "the same link opened a second window"
    );
    assert_eq!(
        routed(&app, first, PROGRAM, cx).as_deref(),
        Some("room/9"),
        "the window raised again was not handed the route"
    );
    open(&format!("duck://{PROGRAM}/room/10"), cx);
    assert_eq!(
        window_count(&app, cx),
        3,
        "another link took the first window"
    );
    open("https://example.com/a", cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/a"));
    assert_eq!(window_count(&app, cx), 3, "an https link opened a window");
    app.windows
        .update(cx, |windows, cx| windows.pop_in(first, cx));
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat", PROGRAM]);
    let before = keys(cx);
    open(&room, cx);
    let after = keys(cx);
    let opened: Vec<_> = after.iter().filter(|key| !before.contains(key)).collect();
    let [again] = opened.as_slice() else {
        panic!("a link whose pane went back on the desk opened {opened:?}");
    };
    assert_eq!(programs(&app, **again, cx), [PROGRAM]);
    assert_eq!(
        routed(&app, **again, PROGRAM, cx).as_deref(),
        Some("room/9")
    );
    assert_eq!(
        programs(&app, console, cx),
        ["chat", PROGRAM],
        "the pane on the desk moved"
    );
}

#[gpui_kit::test]
fn a_views_link_window_opens_its_target_in_a_window_of_its_own(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test};
    use view_wire::methods::Navigation;
    const PROGRAM: &str = "link-window-view";
    const LINKED: &str = "link-window-target";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM, LINKED]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let link = format!("duck://{LINKED}/room/7");
    intent_for_test(
        &app.net.network,
        PROGRAM,
        instance,
        Intent::OpenWindow(link),
    );
    turn(&app, &mut native);
    assert_eq!(programs(&app, console, &native), [PROGRAM]);
    let opened = app.windows.read_with(&native, |windows, _| {
        windows
            .by_window()
            .keys()
            .copied()
            .find(|key| *key != console)
    });
    let Some(opened) = opened else {
        panic!("the link opened no window of its own");
    };
    assert_eq!(programs(&app, opened, &native), [LINKED]);
    let pane =
        desk_of(&app, opened, &native).read_with(&native, |desk, _| desk.get().panes[0].instance);
    assert_eq!(
        crate::runtime::take_route(&app.net.network, LINKED, pane).as_deref(),
        Some("room/7"),
        "the window's view was not handed its route"
    );
    let landed = Navigation::Visit(b"room/7".to_vec());
    let desk = desk_of(&app, opened, &native);
    desk.update(&mut native, |desk, cx| desk.navigate(pane, landed, cx));
    let (leads_back, before) = desk.read_with(&native, |desk, _| {
        (desk.leads_back_from(pane), desk.before(pane))
    });
    assert!(!leads_back, "nobody was anywhere else in its window");
    assert!(!before);
}

fn read_there(app: &Entities, key: WindowKey, native: &VisualTestContext) -> Option<&'static str> {
    desk_of(app, key, native).read_with(native, |desk, _| desk.get().front_pane()?.program())
}

fn instances(app: &Entities, native: &VisualTestContext) -> Vec<u64> {
    app.windows.read_with(native, |windows, cx| {
        let layouts = (windows.by_window().values()).map(|own| own.desk.read(cx).get());
        layouts
            .flat_map(|layout| layout.panes.iter().map(|pane| pane.instance))
            .collect()
    })
}

fn turn_to(app: &Entities, instance: u64, native: &mut VisualTestContext) {
    let (key, _) = pane_at(app, instance, native);
    desk_of(app, key, native).update(native, |desk, cx| {
        let index = desk.get().index_of(instance);
        desk.focus(index.expect("the pane is on this desk"), cx)
    });
    turn(app, native);
}

fn opened_by_a_link(
    app: &Entities,
    (program, instance): (&str, u64),
    link: &str,
    native: &mut VisualTestContext,
) -> u64 {
    use crate::runtime::{Intent, intent_for_test};
    turn_to(app, instance, native);
    let before = instances(app, native);
    let asked = Intent::OpenWindow(link.to_owned());
    intent_for_test(&app.net.network, program, instance, asked);
    turn(app, native);
    let mut after = instances(app, native).into_iter();
    let opened = after.find(|instance| !before.contains(instance));
    opened.expect("the link opened no pane")
}

fn finish(app: &Entities, program: &str, instance: u64, native: &mut VisualTestContext) {
    use crate::runtime::{Intent, intent_for_test};
    let done = Intent::Navigate(view_wire::methods::Navigation::Done);
    intent_for_test(&app.net.network, program, instance, done);
    turn(app, native);
}

#[gpui_kit::test]
fn done_dismisses_what_a_link_opened_and_the_desk_stays_as_it_was_left(cx: &mut TestAppContext) {
    const PAGE: &str = "done-page";
    const LINKED: &str = "done-linked";
    const NEXT: &str = "done-next";
    let (app, console, _, mut native, page) = floating_console(PAGE, cx);
    let roster = crate::runtime::Roster::listing(&[PAGE, LINKED, NEXT]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    crate::runtime::seat_for_test(&app.net.network, LINKED, 320);
    crate::runtime::seat_for_test(&app.net.network, NEXT, 320);
    let link = format!("duck://{LINKED}/room/7");
    for _ in 0..2 {
        let linked = opened_by_a_link(&app, (PAGE, page), &link, &mut native);
        crate::runtime::seat_for_test(&app.net.network, LINKED, 320);
        turn(&app, &mut native);
        ask(&app.net.network, LINKED, linked, Some(true));
        turn(&app, &mut native);
        assert_eq!(window_count(&app, &native), 2, "it floats");
        desk_of(&app, console, &native).update(&mut native, |desk, cx| {
            desk.open(NEXT, crate::ui::layout::Seat::Any, cx)
        });
        turn(&app, &mut native);
        finish(&app, LINKED, linked, &mut native);
        assert_eq!(programs(&app, console, &native), [PAGE, NEXT]);
        assert_eq!(read_there(&app, console, &native), Some(NEXT));
        assert_eq!(window_count(&app, &native), 1, "its window went");
    }
}

#[gpui_kit::test]
fn done_dismisses_a_links_pane_the_person_took_back_to_the_desk_and_no_other(
    cx: &mut TestAppContext,
) {
    const PAGE: &str = "done-back-page";
    const LINKED: &str = "done-back-linked";
    let (app, console, _, mut native, page) = floating_console(PAGE, cx);
    let roster = crate::runtime::Roster::listing(&[PAGE, LINKED]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    crate::runtime::seat_for_test(&app.net.network, LINKED, 320);
    let own = desk_of(&app, console, &native).update(&mut native, |desk, cx| {
        let arrival = ducktape_host::history::Arrival::Front;
        desk.open_new(LINKED, None, None, arrival, cx)
    });
    turn(&app, &mut native);
    let first = format!("duck://{LINKED}/room/7");
    let first = opened_by_a_link(&app, (PAGE, page), &first, &mut native);
    crate::runtime::seat_for_test(&app.net.network, LINKED, 320);
    turn(&app, &mut native);
    ask(&app.net.network, LINKED, first, Some(true));
    turn(&app, &mut native);
    ask(&app.net.network, LINKED, first, None);
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, first, &mut native).0, console);
    let second = format!("duck://{LINKED}/room/8");
    let second = opened_by_a_link(&app, (PAGE, page), &second, &mut native);
    let (apart, _) = pane_at(&app, second, &mut native);
    assert_ne!(apart, console);

    turn_to(&app, first, &mut native);
    finish(&app, LINKED, first, &mut native);
    assert_eq!(programs(&app, console, &native), [PAGE, LINKED]);
    assert_eq!(pane_at(&app, own, &mut native).0, console);
    assert_eq!(pane_at(&app, second, &mut native).0, apart);

    turn_to(&app, own, &mut native);
    finish(&app, LINKED, own, &mut native);
    assert_eq!(pane_at(&app, own, &mut native).0, console, "it is theirs");
}

#[gpui_kit::test]
fn done_puts_a_floating_tab_of_the_persons_own_behind_what_they_read(cx: &mut TestAppContext) {
    const OWN: &str = "done-own";
    const PAGE: &str = "done-own-page";
    let (app, console, _, mut native, own) = floating_console(OWN, cx);
    crate::runtime::seat_for_test(&app.net.network, PAGE, 320);
    ask(&app.net.network, OWN, own, Some(true));
    turn(&app, &mut native);
    assert!(programs(&app, console, &native).is_empty());
    finish(&app, OWN, own, &mut native);
    assert_eq!(read_there(&app, console, &native), Some(OWN));

    ask(&app.net.network, OWN, own, Some(true));
    turn(&app, &mut native);
    desk_of(&app, console, &native).update(&mut native, |desk, cx| {
        desk.open(PAGE, crate::ui::layout::Seat::Any, cx)
    });
    turn(&app, &mut native);
    finish(&app, OWN, own, &mut native);
    assert_eq!(programs(&app, console, &native), [PAGE, OWN]);
    assert_eq!(read_there(&app, console, &native), Some(PAGE));
    assert_eq!(window_count(&app, &native), 1);
}

#[gpui_kit::test]
fn a_card_has_a_fresh_seat_and_never_changes_the_desk(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test};
    use view_wire::methods::Navigation;
    const PROGRAM: &str = "link-card-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    app.rail.update(&mut native, |rail, cx| {
        rail.read_off(crate::runtime::Roster::listing(&[PROGRAM]), cx)
    });
    let overlays = app.windows.read_with(&native, |windows, _| {
        windows.own(console).unwrap().overlays.clone()
    });
    let desk = desk_of(&app, console, &native);
    let mut last = None;
    for step in [Navigation::Back, Navigation::Done] {
        crate::runtime::seat_compiled_for_test(&app.net.network, PROGRAM, PROGRAM, "");
        let ask = Intent::OpenCard(format!("duck://{PROGRAM}/room/7"));
        intent_for_test(&app.net.network, PROGRAM, instance, ask);
        turn(&app, &mut native);
        let card = overlays
            .read_with(&native, |it, _| it.card())
            .expect("the card");
        assert_ne!(card.instance, instance);
        assert_ne!(Some(card.instance), last);
        assert_eq!(
            crate::runtime::take_route(&app.net.network, PROGRAM, card.instance).as_deref(),
            Some("room/7")
        );
        app.seats.read_with(&native, |seats, cx| {
            assert!(
                seats
                    .seat(card.instance)
                    .expect("its seat")
                    .read(cx)
                    .placed()
                    .card
            );
        });
        if let Some(old) = last {
            overlays.update(&mut native, |it, cx| it.close(Overlay::Card(old), cx));
            assert_eq!(
                overlays.read_with(&native, |it, _| *it.get()),
                Some(Overlay::Card(card.instance))
            );
        }
        intent_for_test(
            &app.net.network,
            PROGRAM,
            card.instance,
            Intent::Navigate(step),
        );
        turn(&app, &mut native);
        assert!(overlays.read_with(&native, |it, _| it.card().is_none()));
        desk.read_with(&native, |desk, _| {
            assert_eq!(desk.get().panes.len(), 1);
            assert_eq!(desk.get().panes[0].instance, instance);
        });
        last = Some(card.instance);
    }
}

#[gpui_kit::test]
fn a_views_link_opens_a_tab_behind_it_where_two_do_not_fit_or_a_pane_in_front(
    cx: &mut TestAppContext,
) {
    use crate::runtime::{Intent, intent_for_test};
    use view_wire::methods::Navigation;
    const PROGRAM: &str = "link-pane-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let link = format!("duck://{PROGRAM}/room/7");
    let panes = |native: &VisualTestContext| {
        desk_of(&app, console, native).read_with(native, |desk, _| {
            let layout = desk.get();
            let panes: Vec<u64> = layout.panes.iter().map(|pane| pane.instance).collect();
            let focused = panes[layout.focused()];
            (panes, focused)
        })
    };
    let aside = Intent::OpenAside(link.clone());
    for _a_double_click in 0..2 {
        intent_for_test(&app.net.network, PROGRAM, instance, aside.clone());
        turn(&app, &mut native);
    }
    let (behind, focused) = panes(&native);
    let [asking, opened] = behind.as_slice() else {
        panic!("one tab behind the view: {behind:?}");
    };
    assert_eq!(*asking, instance);
    assert_eq!(focused, instance, "the pane behind took the focus");
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, *opened).as_deref(),
        Some("room/7")
    );
    intent_for_test(&app.net.network, PROGRAM, instance, Intent::OpenPane(link));
    turn(&app, &mut native);
    let (in_front, focused) = panes(&native);
    assert_eq!(in_front, behind, "Beside opened the same item twice");
    assert_eq!(in_front[0], instance);
    assert_eq!(
        focused, in_front[1],
        "the pane in front did not take the focus"
    );
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, in_front[1]).as_deref(),
        Some("room/7")
    );
    let told_before = |seat: u64, native: &VisualTestContext| {
        app.net.seats.read_with(native, |seats, cx| {
            let seat = seats.seat(seat).expect("seated");
            seat.read(cx).placed().before
        })
    };
    let landed = Navigation::Visit(b"room/7".to_vec());
    let desk = desk_of(&app, console, &native);
    desk.update(&mut native, |desk, cx| {
        desk.navigate(in_front[1], landed, cx);
        desk.back(cx);
    });
    assert!(!told_before(in_front[1], &native));
    assert_eq!(panes(&native).1, in_front[1], "Back stays in its tab");
}

/// A window of one view has no desk to split: what its view opens aside is in a window beside it.
#[gpui_kit::test]
fn a_view_in_a_window_of_its_own_opens_a_link_aside_in_another(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test};
    const PROGRAM: &str = "link-aside-popped";
    const LINKED: &str = "link-aside-target";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM, LINKED]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let own = app.windows.update(&mut native, |windows, cx| {
        windows.pop_out(console, 0, None, None, cx)
    });
    let own = own.expect("a window of its own");
    turn(&app, &mut native);
    let aside = Intent::OpenAside(format!("duck://{LINKED}/room/7"));
    intent_for_test(&app.net.network, PROGRAM, instance, aside);
    turn(&app, &mut native);
    assert_eq!(window_count(&app, &native), 3);
    assert_eq!(programs(&app, own, &native), [PROGRAM]);
    let on_the_console = programs(&app, console, &native);
    assert!(!on_the_console.contains(&LINKED), "{on_the_console:?}");
}

#[gpui_kit::test]
fn a_calls_link_goes_to_the_pane_in_the_call_wherever_it_is_asked_to_open(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test};
    use view_wire::methods::Capability;
    const PROGRAM: &str = "link-live-view";
    const ASKER: &str = "link-live-asker";
    cx.executor().allow_parking();
    let live = ducktape_host::render::in_a_live_room();
    let (app, console, _, mut native, call) =
        console_drawing(PROGRAM, live, &[Capability::Live], cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM, ASKER]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    crate::runtime::seat_for_test(&app.net.network, ASKER, 320);
    let asker = desk_of(&app, console, &native).update(&mut native, |desk, cx| {
        let arrival = ducktape_host::history::Arrival::Front;
        desk.open_new(ASKER, None, None, arrival, cx)
    });
    turn(&app, &mut native);
    let is_in_the_call = app.seats.read_with(&native, |seats, cx| {
        let seat = seats.seat(call).expect("its seat");
        seat.read(cx).is_itself_in_a_live_room(cx)
    });
    assert!(is_in_the_call, "its view is not in the call to begin with");
    let link = format!("duck://{PROGRAM}/call/7");
    for asked in [
        Intent::OpenPane(link.clone()),
        Intent::OpenAside(link.clone()),
        Intent::OpenWindow(link.clone()),
        Intent::OpenCard(link.clone()),
        Intent::OpenLink(link.clone()),
    ] {
        let said = format!("{asked:?}");
        let desk = desk_of(&app, console, &native);
        desk.update(&mut native, |desk, cx| {
            let mut panes = desk.get().panes.iter();
            let at = panes.position(|pane| pane.instance == asker);
            desk.focus_for_link(at.expect("the asker's pane"), cx)
        });
        turn(&app, &mut native);
        intent_for_test(&app.net.network, ASKER, asker, asked);
        turn(&app, &mut native);
        let (panes, focused) = desk.read_with(&native, |desk, _| {
            let layout = desk.get();
            (layout.panes.len(), layout.panes[layout.focused()].instance)
        });
        assert_eq!((panes, focused), (2, call), "{said}");
        assert_eq!(window_count(&app, &native), 1, "{said}");
        assert_eq!(
            crate::runtime::take_route(&app.net.network, PROGRAM, call).as_deref(),
            Some("call/7"),
            "{said}"
        );
    }

    let overlays = app.windows.read_with(&native, |windows, _| {
        windows.own(console).unwrap().overlays.clone()
    });
    crate::runtime::seat_compiled_for_test(&app.net.network, ASKER, ASKER, "");
    intent_for_test(
        &app.net.network,
        ASKER,
        asker,
        Intent::OpenCard(format!("duck://{ASKER}/draft")),
    );
    turn(&app, &mut native);
    let first = overlays.read_with(&native, |it, _| it.card().unwrap().instance);
    intent_for_test(
        &app.net.network,
        ASKER,
        first,
        Intent::OpenCard("not a link".into()),
    );
    turn(&app, &mut native);
    assert_eq!(
        overlays.read_with(&native, |it, _| it.card().unwrap().instance),
        first
    );
    crate::runtime::seat_compiled_for_test(&app.net.network, ASKER, ASKER, "");
    intent_for_test(
        &app.net.network,
        ASKER,
        first,
        Intent::OpenCard(format!("duck://{ASKER}/next")),
    );
    turn(&app, &mut native);
    let second = overlays.read_with(&native, |it, _| it.card().unwrap().instance);
    assert_ne!(first, second);
    intent_for_test(&app.net.network, ASKER, second, Intent::OpenCard(link));
    turn(&app, &mut native);
    assert!(overlays.read_with(&native, |it, _| it.card().is_none()));
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, call).as_deref(),
        Some("call/7")
    );
}

#[gpui_kit::test]
fn a_link_from_a_card_to_its_own_program_goes_to_the_desk(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test, notify::Entry};
    use view_wire::methods::LinkPlace;
    const PROGRAM: &str = "link-in-card";
    cx.executor().allow_parking();
    let (app, console, _, mut native, pane) = floating_console(PROGRAM, cx);
    listed(&app, &[PROGRAM], &mut native);
    let overlays = app.windows.read_with(&native, |windows, _| {
        windows.own(console).unwrap().overlays.clone()
    });
    let link = format!("duck://{PROGRAM}/room/7");
    let row = Entry {
        program: PROGRAM.into(),
        link: link.clone(),
        ..Default::default()
    };
    for press in [
        Intent::OpenLink(link.clone()),
        Intent::OpenLinkFrom(link, 7),
        Intent::OpenHeld(row.into(), LinkPlace::Here),
    ] {
        crate::runtime::seat_compiled_for_test(&app.net.network, PROGRAM, PROGRAM, "");
        let show = Intent::OpenCard(format!("duck://{PROGRAM}/draft"));
        intent_for_test(&app.net.network, PROGRAM, pane, show);
        turn(&app, &mut native);
        let card = overlays.read_with(&native, |it, _| it.card().unwrap().instance);
        intent_for_test(&app.net.network, PROGRAM, card, press);
        turn(&app, &mut native);
        assert!(overlays.read_with(&native, |it, _| it.card().is_none()));
        assert_eq!(
            routed(&app, console, PROGRAM, &native).as_deref(),
            Some("room/7")
        );
    }
}

/// A link that opens nothing says so until there was time to read it, and the same link again while
/// that is up draws nothing.
#[gpui_kit::test]
fn a_bad_links_notice_goes_once_it_was_read_and_the_same_one_again_is_no_news(
    cx: &mut TestAppContext,
) {
    let (app, _) = console(cx);
    app.session.update(cx, |session, cx| {
        let mut state = SessionState::booted(&ducktape_host::session::KnownState::load());
        state.chain = "testkit#0a1b2c3d".into();
        session.seed(state, cx);
    });
    listed(&app, &["notice-test"], cx);
    let (seen, _seen) = notifies(&app.toast, cx);
    let toast = |cx: &TestAppContext| {
        app.toast
            .read_with(cx, |toast, _| english(toast.standing()))
    };
    let open = |cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_link(
                &windows.home().clone(),
                "duck://testkit-0a1b2c3d/notice-test-nowhere/x",
                None,
                cx,
            )
        })
    };
    open(cx);
    let said = toast(cx);
    assert!(said.contains("Notice test nowhere"), "{said:?}");
    cx.executor()
        .advance_clock(ducktape_host::session::SHOWN_FOR);
    open(cx);
    cx.run_until_parked();
    assert_eq!((toast(cx), seen.get()), (said, 1));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(16));
    cx.run_until_parked();
    assert_eq!((toast(cx).as_str(), seen.get()), ("", 2));
}

/// A pick and a link both land in the console's desk at once, each of
/// them; leaving the network empties every window, keeping its measure,
/// closes what is open over it, and takes the badges, the active program
/// and the program list with it: a link then opens nothing, never a
/// program of the network left.
#[gpui_kit::test]
fn spotlight_and_links_both_land_in_the_desk_and_leaving_clears_it(cx: &mut TestAppContext) {
    // leaving locks the signer: the seat is one for the process
    let (app, key) = console(cx);
    the_platform_reports_the_size_it_gave(&app, key, cx);
    let room = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().desk);
    listed(&app, &["pane-link"], cx);
    app.rail
        .update(cx, |rail, cx| rail.set_badge("pane-link", 2, cx));
    app.windows.update(cx, |windows, cx| {
        windows.select_view("forge", &windows.home().clone(), cx);
        windows.open_link(&windows.home().clone(), "duck://pane-link/x", None, cx);
    });
    assert_eq!(programs(&app, key, cx), ["chat", "forge", "pane-link"]);
    assert_eq!(active(&app, cx), Some("pane-link"));
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    overlays.update(cx, |it, cx| it.open(Overlay::Spotlight, cx));
    let connected = SessionState {
        connected: true,
        ..SessionState::default()
    };
    app.session.update(cx, |session, cx| {
        session.seed(connected, cx);
        session.disconnect(cx)
    });
    cx.run_until_parked();
    let layout = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().clone());
    assert!(layout.panes.is_empty(), "leaving left panes");
    assert_eq!(layout.desk, room);
    assert!(!layout.initialized);
    assert_eq!(active(&app, cx), None);
    assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
    assert!(app.rail.read_with(cx, |rail, _| rail.badges().is_empty()));
    assert!(
        app.rail.read_with(cx, |rail, _| rail.rows().is_empty()),
        "the left network's programs are still listed"
    );
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&windows.home().clone(), "duck://pane-link/x", None, cx)
    });
    assert_eq!(
        active(&app, cx),
        None,
        "a link opened a program of the network left"
    );
    assert!(programs(&app, key, cx).is_empty());
    assert!(
        !app.toast
            .read_with(cx, |toast, _| toast.standing().is_empty())
    );
}

/// A badge set before its view opens stays until the view clears it.
#[gpui_kit::test]
fn opening_a_view_keeps_its_badge_until_the_view_clears_it(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    app.rail
        .update(cx, |rail, cx| rail.set_badge("chat", 3, cx));
    app.windows.update(cx, |windows, cx| {
        windows.select_view("chat", &windows.home().clone(), cx)
    });
    assert_eq!(app.rail.read_with(cx, |rail, _| rail.badge("chat")), 3);
    app.rail
        .update(cx, |rail, cx| rail.set_badge("chat", 0, cx));
    assert!(app.rail.read_with(cx, |rail, _| rail.badges().is_empty()));
}

/// What was done is said for 3.6 s on its own clock and goes by itself: one
/// notify up, one down, none between.
#[gpui_kit::test]
fn what_was_done_is_said_for_3_6_s_with_two_notifies(cx: &mut TestAppContext) {
    let app = cx.update(entities);
    let (seen, _seen) = notifies(&app.toast, cx);
    let up = |cx: &TestAppContext| app.toast.read_with(cx, |toast, _| english(toast.passing()));
    let say = |cx: &mut TestAppContext| {
        app.toast
            .update(cx, |toast, cx| toast.done(Phrase::as_is("Saved."), cx))
    };
    say(cx);
    assert_eq!(up(cx), "Saved.");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(3500));
    cx.run_until_parked();
    assert_eq!(
        (up(cx).as_str(), seen.get()),
        ("Saved.", 1),
        "it moved before its time"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!((up(cx).as_str(), seen.get()), ("", 2));
    say(cx);
    say(cx);
    assert_eq!(seen.get(), 3, "the same notice again is no news");
}

/// What failed is said, whatever is done meanwhile, until the reader dismisses it; a node not
/// reached is said no longer once a node is reached for again.
#[gpui_kit::test]
fn a_failure_goes_at_once_where_it_is_dismissed_or_no_longer_so(cx: &mut TestAppContext) {
    use ducktape_host::session::{SHOWN_FOR, SessionEvent};
    let app = cx.update(entities);
    let up = |cx: &TestAppContext| {
        app.toast
            .read_with(cx, |toast, _| english(toast.standing()))
    };
    let say = |event: SessionEvent, cx: &mut TestAppContext| {
        app.session.update(cx, |_, cx| cx.emit(event));
        cx.run_until_parked();
    };
    let something_is_done = |cx: &mut TestAppContext| {
        app.toast
            .update(cx, |toast, cx| toast.done(Phrase::as_is("Copied"), cx));
        cx.executor().advance_clock(SHOWN_FOR);
        cx.run_until_parked();
    };
    say(SessionEvent::Failed(Phrase::as_is("Not saved.")), cx);
    something_is_done(cx);
    assert_eq!(up(cx), "Not saved.");
    say(SessionEvent::Reaching, cx);
    assert_eq!(up(cx), "Not saved.", "reaching a node saved nothing");
    app.toast.update(cx, |toast, cx| toast.dismiss(cx));
    assert_eq!(up(cx), "");

    let missed = "Nothing answered.";
    app.toast
        .update(cx, |toast, cx| toast.unreached(Phrase::as_is(missed), cx));
    something_is_done(cx);
    assert_eq!(up(cx), "Nothing answered.");
    say(SessionEvent::Reaching, cx);
    assert_eq!(up(cx), "", "a node is being reached for");
}

/// The app runs on with no window open, and what failed meanwhile waits for one to be read in.
#[gpui_kit::test]
fn what_failed_with_no_window_open_has_its_time_once_one_is(cx: &mut TestAppContext) {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        entities(cx)
    });
    let up = |cx: &TestAppContext| {
        app.toast
            .read_with(cx, |toast, _| english(toast.standing()))
    };
    let pass = |seconds: u64, cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(seconds));
        cx.run_until_parked();
    };
    app.toast.update(cx, |toast, cx| {
        toast.failed(Phrase::as_is("Not saved."), cx)
    });
    pass(60, cx);
    assert_eq!(up(cx), "Not saved.", "it went with no window to read it in");
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    pass(4, cx);
    assert_eq!(up(cx), "Not saved.");
    pass(2, cx);
    assert_eq!(up(cx), "");
}

fn close_console(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(window_count(app, cx), 0, "the console never closed");
}

#[gpui_kit::test]
fn the_app_outlives_its_last_window_until_quit(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    close_console(&app, key, cx);
    assert!(!cx.quit_asked(), "closing the last window quit the app");
    app.windows.update(cx, |windows, cx| {
        windows.launched(crate::shell::Launch::default(), cx)
    });
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 1, "a later launch opened no window");
    app.windows.update(cx, |windows, cx| windows.quit(cx));
    cx.run_until_parked();
    assert!(cx.quit_asked(), "Quit left the app running");
}

#[gpui_kit::test]
fn a_link_opened_with_every_window_closed_opens_its_program(cx: &mut TestAppContext) {
    const PROGRAM: &str = "windowless-link";
    let (app, key) = console(cx);
    listed(&app, &[PROGRAM], cx);
    close_console(&app, key, cx);
    app.windows.update(cx, |windows, cx| {
        let home = windows.home().clone();
        windows.open_link(&home, &format!("duck://{PROGRAM}/room/9"), None, cx)
    });
    cx.run_until_parked();
    let console = app.windows.read_with(cx, |windows, _| windows.console());
    let console = console.expect("the link opened no window");
    assert_eq!(
        routed(&app, console, PROGRAM, cx).as_deref(),
        Some("room/9")
    );
}

/// A node answering (`SessionEvent::Connected`) brings the console back:
/// with its window closed to the tray, a new one opens.
#[gpui_kit::test]
fn a_node_answering_reopens_a_closed_console(cx: &mut TestAppContext) {
    use super::SessionEvent;
    let (app, key) = console(cx);
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 0, "the console never closed");
    app.session.update(cx, |_, cx| {
        cx.emit(SessionEvent::Connected {
            origin: String::new(),
        })
    });
    cx.run_until_parked();
    assert_eq!(
        window_count(&app, cx),
        1,
        "the node answered and no console came"
    );
}

/// A notice setting saved reaches the file and `Prefs` in the call that
/// saved it, with one notify; a reload after it moves nothing.
#[gpui_kit::test]
fn a_pref_write_notifies_once_and_reaches_disk(cx: &mut TestAppContext) {
    use crate::runtime::notify;
    let app = cx.update(entities);
    let front = |cx: &TestAppContext| {
        app.prefs
            .read_with(cx, |prefs, _| prefs.get().notify.in_front)
    };
    let next = !front(cx);
    let (seen, _seen) = notifies(&app.prefs, cx);
    app.prefs
        .update(cx, |prefs, cx| prefs.set_notify_in_front(next, cx));
    assert_eq!(front(cx), next, "the saved setting never reached Prefs");
    assert_eq!(
        notify::Settings::load().in_front,
        next,
        "the saved setting never reached the file"
    );
    app.prefs.update(cx, |prefs, cx| prefs.reload(cx));
    assert_eq!(seen.get(), 1, "the save, and nothing after it");
}

/// The door's walk puts a saved notice setting back: `Prefs` follows the
/// file back, not only the next save.
#[gpui_kit::test]
fn a_kept_notice_setting_put_back_reaches_the_prefs_slice(cx: &mut TestAppContext) {
    use crate::shell::layers::Kept;
    let (app, key) = console(cx);
    let front = |cx: &TestAppContext| {
        app.prefs
            .read_with(cx, |prefs, _| prefs.get().notify.in_front)
    };
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let kept = cx
        .update_window(handle, |_, window, cx| Kept::of(window, cx))
        .unwrap()
        .expect("the console is the shell's");
    let before = front(cx);
    app.prefs
        .update(cx, |prefs, cx| prefs.set_notify_in_front(!before, cx));
    cx.update(|cx| kept.restore(cx));
    assert_eq!(
        front(cx),
        before,
        "Prefs kept the setting the walk put back"
    );
}

/// The door's walk puts the layout back as it found it, not picked, in
/// `Prefs` as in the file.
#[gpui_kit::test]
fn a_kept_layout_put_back_reaches_the_prefs_slice(cx: &mut TestAppContext) {
    use crate::backend::{Layout, load_layout};
    use crate::shell::layers::Kept;
    let (app, key) = console(cx);
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let kept = cx
        .update_window(handle, |_, window, cx| Kept::of(window, cx))
        .unwrap()
        .expect("the console is the shell's");
    app.prefs
        .update(cx, |prefs, cx| prefs.set_layout(Layout::Sidebar, cx));
    cx.update(|cx| kept.restore(cx));
    let layout = app.prefs.read_with(cx, |prefs, _| prefs.get().layout);
    assert_eq!((layout, load_layout()), (None, None));
}

/// The appearance chosen reaches the theme, and what the theme says the
/// OS is comes back into `Prefs`.
#[gpui_kit::test]
fn an_appearance_change_syncs_the_theme(cx: &mut TestAppContext) {
    use gpui_kit::component::Theme;
    let (app, _) = console(cx);
    let dark = |cx: &mut TestAppContext| {
        (
            cx.update(|cx| Theme::global(cx).is_dark()),
            app.prefs.read_with(cx, |prefs, _| prefs.get().system_dark),
        )
    };
    for (mode, expected) in [
        (crate::backend::Appearance::Dark, true),
        (crate::backend::Appearance::Light, false),
    ] {
        app.prefs
            .update(cx, |prefs, cx| prefs.set_appearance(mode, cx));
        cx.run_until_parked();
        assert_eq!(dark(cx), (expected, expected), "{mode:?}");
        assert_eq!(
            crate::backend::load_appearance(),
            mode,
            "the appearance never reached the file"
        );
    }
}

#[gpui_kit::test]
fn the_look_goes_with_the_system_while_a_window_is_open(cx: &mut TestAppContext) {
    use crate::backend::Appearance;
    use gpui_kit::WindowAppearance;
    let (app, _, _, mut native, _) = floating_console("look-goes-with-the-system", cx);
    for (chosen, goes_along) in [(Appearance::System, true), (Appearance::Light, false)] {
        app.prefs
            .update(&mut native, |prefs, cx| prefs.set_appearance(chosen, cx));
        for (system, is_dark) in [
            (WindowAppearance::Dark, goes_along),
            (WindowAppearance::Light, false),
        ] {
            native.simulate_appearance_change(system);
            native.run_until_parked();
            let drawn = native.update(|_, cx| gpui_kit::component::Theme::global(cx).is_dark());
            let told = (app.prefs).read_with(&native, |prefs, _| prefs.get().dark());
            let said = format!("{chosen:?} on {system:?}");
            assert_eq!((drawn, told), (is_dark, is_dark), "{said}");
        }
    }
}

#[gpui_kit::test]
fn a_window_opens_in_the_look_the_system_took_while_none_was_open(cx: &mut TestAppContext) {
    use crate::backend::Appearance;
    use gpui_kit::WindowAppearance;
    let (app, key) = console(cx);
    close_console(&app, key, cx);
    for (chosen, system, is_dark) in [
        (Appearance::System, WindowAppearance::Dark, true),
        (Appearance::System, WindowAppearance::Light, false),
        (Appearance::Light, WindowAppearance::Dark, false),
    ] {
        app.prefs
            .update(cx, |prefs, cx| prefs.set_appearance(chosen, cx));
        cx.run_until_parked();
        cx.simulate_system_appearance(system);
        app.windows.update(cx, |windows, cx| {
            windows.launched(crate::shell::Launch::default(), cx)
        });
        cx.run_until_parked();
        let key = (app.windows.read_with(cx, |windows, _| windows.console()))
            .expect("the launch opened no window");
        let drawn = cx.update(|cx| gpui_kit::component::Theme::global(cx).is_dark());
        let told = app.prefs.read_with(cx, |prefs, _| prefs.get().dark());
        assert_eq!(
            (drawn, told),
            (is_dark, is_dark),
            "{chosen:?} on {system:?}"
        );
        close_console(&app, key, cx);
    }
}

/// A line dragged between two windows moves the desk and leaves the chrome's
/// slice still; a focus that brings another program forward moves it once.
#[gpui_kit::test]
fn the_bar_follows_focus_and_not_the_line_between_windows(cx: &mut TestAppContext) {
    use crate::shell::{layers::tests::draw_as, layouts::DrawnLayout};
    let (app, key) = console(cx);
    draw_as(&app, DrawnLayout::Bar, cx);
    let desk = desk_of(&app, key, cx);
    desk.update(cx, |desk, cx| {
        desk.resize((1200., 700.), cx);
        desk.open("front-test-view", crate::ui::layout::Seat::Any, cx);
        desk.carry(crate::ui::layout::Side::Right, cx);
    });
    let chrome = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().chrome.clone());
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    assert_eq!(programs(&app, key, cx), ["chat", "front-test-view"]);
    assert_eq!(layout.focused(), 1);
    let (desks, _desks) = notifies(&desk, cx);
    let (chromes, _chromes) = notifies(&chrome, cx);
    let stood = layout.lines()[0].at.x;
    desk.update(cx, |desk, cx| desk.move_line(0, stood + 10., cx));
    let stands = desk.read_with(cx, |desk, _| desk.get().lines()[0].at.x);
    assert_eq!(stands, stood + 10.);
    assert_eq!(desks.get(), 1, "the line did not move the desk");
    assert_eq!(chromes.get(), 0, "a dragged line moved the chrome");
    desk.update(cx, |desk, cx| desk.focus(0, cx));
    assert_eq!(chromes.get(), 1, "the focus moved and the chrome did not");
    assert_eq!(
        chrome.read_with(cx, |chrome, _| chrome.get().bar.tabs.focused),
        Some("chat")
    );
    assert_eq!(active(&app, cx), Some("chat"));
}

/// What opens over a window's desk is heard here: "Add a device…" stays up over a device that came in, to say so, and
/// its closing forgets what it found.
#[gpui_kit::test]
fn the_windows_follow_what_opens_over_a_desk(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    let overlays =
        (app.windows).read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    overlays.update(cx, |it, cx| it.open(Overlay::Approve, cx));
    app.account.update(cx, |account, cx| {
        let found = ducktape_host::session::tests::join_request(vec![7; 32]);
        let mut state = account.get().clone();
        state.approve = Approving::Sent(found.fingerprint());
        account.seed(state, None, Some(found), cx);
    });
    app.account
        .update(cx, |account, cx| account.approve_done(Ok(()), cx));
    cx.run_until_parked();
    let step = |cx: &TestAppContext| {
        (app.account).read_with(cx, |account, _| account.get().approve.clone())
    };
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Approve)
    );
    assert_eq!(step(cx), Approving::Added);
    overlays.update(cx, |it, cx| it.close(Overlay::Approve, cx));
    cx.run_until_parked();
    assert_eq!(
        step(cx),
        Approving::default(),
        "Approve closed and kept what it found"
    );
}

/// A view's ask waits behind what the person has open: with "Add a
/// device…" up, the ask leaves it there (its card is the same frame, Approve
/// in the same spot: a view in a pop-out window could land it under a press
/// meant for the device); the card shows once that closes, and a bare desk
/// shows it at once.
#[gpui_kit::test]
fn a_views_ask_never_replaces_an_open_dialog(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    let (app, key) = console(cx);
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    let open = |cx: &TestAppContext| overlays.read_with(cx, |it, _| *it.get());
    let words = InEach::<consent::Card>::default();
    overlays.update(cx, |it, cx| it.open(Overlay::Approve, cx));
    let _told = consent::queue("chat", 0, words.clone()).expect("queued");
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(open(cx), Some(Overlay::Approve), "the ask waits its turn");
    let (asked, _) = consent::front().expect("still waiting");
    overlays.update(cx, |it, cx| it.close(Overlay::Approve, cx));
    cx.run_until_parked();
    assert_eq!(open(cx), Some(Overlay::Consent(asked)), "its turn came");
    assert!(!consent::answer(asked, false));
    cx.run_until_parked();
    // the person's own close refuses it; nothing waits, nothing reopens
    overlays.update(cx, |it, cx| it.close(Overlay::Consent(asked), cx));
    cx.run_until_parked();
    assert_eq!(open(cx), None);
    let _told = consent::queue("chat", 0, words).expect("queued");
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    let (asked, _) = consent::front().unwrap();
    assert_eq!(
        open(cx),
        Some(Overlay::Consent(asked)),
        "a bare desk shows it at once"
    );
    consent::answer(asked, false);
    overlays.update(cx, |it, cx| it.close(Overlay::Consent(asked), cx));
    cx.run_until_parked();
}

/// A card whose request is gone (refused after it was queued, or its view
/// torn down) follows it off: the shell's sync closes it, and nothing is
/// left for Approve to tell.
#[gpui_kit::test]
fn a_card_follows_its_request_off(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    let (app, key) = console(cx);
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    let told = consent::queue("chat", 0, Default::default()).expect("queued");
    let (asked, _) = consent::front().unwrap();
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Consent(asked))
    );
    drop(told);
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        None,
        "the card went with its request"
    );
    assert_eq!(consent::front(), None);
}

#[gpui_kit::test]
fn a_windows_first_frame_tells_the_updater_it_came_up(cx: &mut TestAppContext) {
    let before = crate::update::came_up_here();
    let (app, key) = console(cx);
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update_window(handle, |_, window, cx| window.simulate_next_frame(cx))
        .unwrap();
    assert_eq!(crate::update::came_up_here(), before + 1);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[gpui_kit::test]
fn a_second_launch_brings_an_invite_to_the_network_already_asking_for_one(cx: &mut TestAppContext) {
    use super::tests::{source, status};
    use commonware_cryptography::{Signer as _, ed25519::PrivateKey};
    use node_seal::reach::{Access, Coordinator, Pass};

    const HERE: &str = "http://127.0.0.1:1";
    cx.executor().allow_parking();
    let (app, _) = console(cx);
    app.session.update(cx, |session, cx| {
        session.connect_through(HERE.into(), source(|_| Ok(status(1))).0, cx);
    });
    cx.run_until_parked();
    let node = PrivateKey::from_seed(41);
    let access = Access {
        node: node.public_key().as_ref().try_into().unwrap(),
        chain: status(1).network,
        coordinators: vec![Coordinator {
            key: [7; 32],
            at: "127.0.0.1:9".into(),
        }],
        sequence: 1,
    };
    let mut pass = Pass {
        signed: access.sign(&node),
        invite: None,
    };
    assert!(ducktape_host::backend::note_access(HERE, pass.clone()));
    app.account.update(cx, |account, cx| {
        account
            .seat()
            .answer_open(Ok(Some(super::account_tests::key(0xcd))));
        account.seat_moved(cx);
        account.invite_wanted(Ok(true), cx);
        let key = account.get().signer_key().to_owned();
        account.resolved(HERE, &key, None, cx);
    });
    cx.run_until_parked();
    let name = super::Screen::Account {
        step: super::AccountStep::Name,
    };
    assert_eq!(app.screen.read_with(cx, |screen, _| *screen.get()), name);
    let (tell, asked) = std::sync::mpsc::channel();
    app.account.update(cx, |account, cx| {
        let client = account
            .client()
            .unanswered(move |url| _ = tell.send(url.to_owned()));
        client.heard(status(1).anchor());
        let keyring = account.keyring().to_owned();
        let seat = account.seat().clone();
        let coming_in = account.get().coming_in;
        assert!(!account.take_up(keyring, client, seat, coming_in, cx));
    });
    let bring = |pass: &Pass, cx: &mut TestAppContext| {
        let launch = crate::shell::Launch {
            args: vec![pass.linked()],
            ..Default::default()
        };
        app.windows
            .update(cx, |windows, cx| windows.launched(launch, cx));
        cx.run_until_parked();
        assert!(
            app.windows
                .read_with(cx, |windows, _| windows.home().session == app.session)
        );
        assert_eq!(app.screen.read_with(cx, |screen, _| *screen.get()), name);
        assert!(
            app.account
                .read_with(cx, |account, _| account.get().uninvited)
        );
    };
    bring(&pass, cx);
    assert_eq!(asked.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
    pass.invite = Some([5; 32]);
    bring(&pass, cx);
    let query = format!("{HERE}{}", noded_client::wire::route::QUERY);
    assert_eq!(asked.try_recv(), Ok(query));
}

#[gpui_kit::test]
fn a_start_at_login_tells_the_updater_it_came_up(cx: &mut TestAppContext) {
    let before = crate::update::came_up_here();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        entities(cx)
    });
    let launch = crate::shell::Launch {
        args: vec![crate::shell::AT_LOGIN.into()],
        ..Default::default()
    };
    cx.update(|cx| crate::shell::boot::console(&app, None, launch, cx));
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 0);
    assert_eq!(crate::update::came_up_here(), before + 1);
}

/// The app as the OS starts it at login, its desk up and its node answering.
fn at_login(cx: &mut TestAppContext) -> Entities {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let launch = crate::shell::Launch {
        args: vec![crate::shell::AT_LOGIN.into()],
        ..Default::default()
    };
    cx.update(|cx| crate::shell::boot::console(&app, None, launch, cx));
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            chain: "login#3a3a3a3a".into(),
            ..SessionState::default()
        };
        session.seed(state, cx);
        cx.emit(super::SessionEvent::Connected {
            origin: String::new(),
        });
    });
    cx.run_until_parked();
    assert_eq!(
        window_count(&app, cx),
        0,
        "a node answered and a window opened"
    );
    app
}

#[gpui_kit::test]
fn a_seat_that_locks_before_the_app_is_opened_brings_up_no_window(cx: &mut TestAppContext) {
    let app = at_login(cx);
    for screen in [
        super::Screen::Unlock { awaiting: false },
        super::Screen::Desk,
        super::Screen::Unlock { awaiting: false },
    ] {
        app.screen.update(cx, |shown, cx| _ = shown.set(screen, cx));
        cx.run_until_parked();
        assert_eq!(window_count(&app, cx), 0);
    }
    app.windows.update(cx, |windows, cx| {
        windows.launched(crate::shell::Launch::default(), cx)
    });
    cx.run_until_parked();
    assert_eq!(
        window_count(&app, cx),
        1,
        "opening the app shows its key step"
    );
}

#[gpui_kit::test]
fn settings_opened_from_the_tray_after_a_start_at_login_open_alone(cx: &mut TestAppContext) {
    let app = at_login(cx);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    app.session.update(cx, |_, cx| {
        cx.emit(super::SessionEvent::Connected {
            origin: String::new(),
        })
    });
    cx.run_until_parked();
    let (console, open) = app.windows.read_with(cx, |windows, _| {
        (windows.console(), windows.handles().len())
    });
    assert_eq!((console, open), (None, 1));
}

fn pressed_after_login(
    pressed: &str,
    press: impl FnOnce(&mut Windows, &mut gpui_kit::Context<Windows>),
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let app = at_login(cx);
    app.windows.update(cx, press);
    cx.run_until_parked();
    let console = app.windows.read_with(cx, |windows, _| windows.console());
    assert!(console.is_some(), "{pressed} showed no window");
}

#[gpui_kit::test]
fn a_network_picked_after_a_start_at_login_shows_the_app_reaching_it(cx: &mut TestAppContext) {
    use crate::backend::{NetworkRecord, NodeRecord};
    const PICKED: &str = "http://127.0.0.1:8";
    cx.executor().allow_parking();
    let app = at_login(cx);
    let known = super::KnownState {
        networks: vec![NetworkRecord {
            network: "picked".into(),
            genesis: Some([8; 32]),
            nodes: vec![NodeRecord {
                url: PICKED.into(),
                ..NodeRecord::default()
            }],
            ..NetworkRecord::default()
        }],
        ..super::KnownState::default()
    };
    app.session.update(cx, |session, cx| {
        let still_connecting = SessionState {
            connecting: true,
            ..session.get().clone()
        };
        session.seed(still_connecting, cx)
    });
    (app.known).update(cx, |it, cx| it.seed(known, cx));
    cx.run_until_parked();
    app.windows
        .update(cx, |windows, cx| windows.switch(PICKED.into(), cx));
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 1);
}

#[gpui_kit::test]
fn a_press_after_a_start_at_login_shows_the_window_it_needs(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
    cx_c: &mut TestAppContext,
    cx_d: &mut TestAppContext,
) {
    pressed_after_login("Open", |windows, cx| windows.raise_console(cx), cx_a);
    pressed_after_login(
        "Account with no key open",
        |windows, cx| windows.show_account(cx),
        cx_b,
    );
    pressed_after_login(
        "a network never reached before",
        |windows, cx| windows.switch("http://127.0.0.1:9".into(), cx),
        cx_c,
    );
    let link = "duck://login-3a3a3a3a/chat/room/9".to_owned();
    pressed_after_login(
        "a link",
        |windows, cx| windows.hold_links(vec![link], cx),
        cx_d,
    );
}

// ---------- Keep on Top ----------

/// What the test platform was told to keep above (window, on), since the
/// last look.
fn told_above() -> Vec<(gpui_kit::WindowId, bool)> {
    crate::shell::windows::KEPT_ABOVE.with_borrow_mut(std::mem::take)
}

fn on_top(app: &Entities, key: WindowKey, cx: &TestAppContext) -> bool {
    app.windows.read_with(cx, |windows, _| windows.on_top(key))
}

/// ⌘⇧T in a pop-out keeps that window above other apps' windows and no
/// other; pressed again, it lets it back among them.
#[gpui_kit::test]
fn keep_on_top_keeps_the_window_it_was_pressed_in_and_no_other(cx: &mut TestAppContext) {
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    let (popped, handle, _) =
        crate::shell::layers::tests::pop_out(&app, console, &view, &mut native);
    told_above();
    let mut window = gpui_kit::VisualTestContext::from_window(handle, &native);
    window.simulate_keystrokes("secondary-shift-t");
    window.run_until_parked();
    assert!(on_top(&app, popped, &window), "the pop-out is kept on top");
    assert!(
        !on_top(&app, console, &window),
        "the console stays among the others"
    );
    assert_eq!(told_above(), [(handle.window_id(), true)]);
    window.simulate_keystrokes("secondary-shift-t");
    window.run_until_parked();
    assert!(!on_top(&app, popped, &window));
    assert_eq!(told_above(), [(handle.window_id(), false)]);
}

/// A window kept on top stays so as it is raised, loses and gains the
/// front and has a pane popped out of it and back (the platform is told
/// nothing again); the macOS menu's check follows the window in front; a
/// window that closes is forgotten.
#[gpui_kit::test]
fn keep_on_top_holds_through_raising_and_panes_moving(cx: &mut TestAppContext) {
    use crate::shell::layers::tests::pop_out;
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    let console_window = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&console]);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    told_above();
    app.windows.update(&mut native, |windows, cx| {
        windows.toggle_on_top(console, cx)
    });
    native.run_until_parked();
    let menu = |native: &VisualTestContext| {
        app.windows
            .read_with(native, |windows, _| windows.menu_on_top())
    };
    assert!(on_top(&app, console, &native));
    assert!(menu(&native), "the menu checks the window in front");
    assert_eq!(told_above(), [(console_window.window_id(), true)]);

    let (popped, handle, _) = pop_out(&app, console, &view, &mut native);
    native.update(|_, cx| {
        handle
            .update(cx, |_, window, _| window.activate_window())
            .unwrap()
    });
    native.run_until_parked();
    assert!(!menu(&native), "the pop-out in front is not on top");
    app.windows
        .update(&mut native, |windows, cx| windows.toggle_on_top(popped, cx));
    native.run_until_parked();
    assert!(menu(&native));

    app.windows
        .update(&mut native, |windows, cx| windows.raise(console, cx));
    native.run_until_parked();
    assert!(on_top(&app, console, &native));
    assert!(menu(&native), "the console in front again");
    app.windows
        .update(&mut native, |windows, cx| windows.pop_in(popped, cx));
    native.run_until_parked();
    assert!(on_top(&app, console, &native), "its pane came back");
    assert!(
        !on_top(&app, popped, &native),
        "the closed window is forgotten"
    );
    assert_eq!(
        told_above(),
        [(handle.window_id(), true)],
        "nothing but the pop-out's own Keep on Top told the platform"
    );
}

/// Search's "Keep on top" acts on the console, where Search draws, and
/// reports ⌘⇧T as Help lists it (AX-114).
#[gpui_kit::test]
fn search_keeps_the_console_on_top(cx: &mut TestAppContext) {
    use crate::shell::entities::Spot;
    use crate::shell::layers::tests::{run_spot, show};
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    show(&view, Some(Overlay::Spotlight), &mut native);
    told_above();
    run_spot(&view, Spot::KeepOnTop(console), &mut native);
    native.run_until_parked();
    assert!(on_top(&app, console, &native));
    assert_eq!(told_above().len(), 1);
}

// ---------- a view's float ----------

/// The huddle's float: its view laid out 320 by 200, never under 240 by
/// 150, kept on top.
const FLOAT: view_wire::methods::Float = view_wire::methods::Float {
    width: 320,
    height: 200,
    min_width: 240,
    min_height: 150,
    on_top: true,
};

/// What `program`'s view in the pane with `instance` asks next: `float`
/// (`host.float`, kept on top as `on_top` says), or `None` to unfloat
/// (`host.unfloat`).
fn ask(network: &crate::runtime::Network, program: &str, instance: u64, float: Option<bool>) {
    use crate::runtime::{Intent, intent_for_test};
    let intent = match float {
        Some(on_top) => Intent::Float(view_wire::methods::Float { on_top, ..FLOAT }),
        None => Intent::Unfloat,
    };
    intent_for_test(network, program, instance, intent);
}

/// A console showing `program`'s view, its own minimum 560 (the huddle's),
/// alone on the desk and seated: the app, the console, its root, the
/// window, and the pane's instance.
fn floating_console(
    program: &'static str,
    cx: &mut TestAppContext,
) -> (
    Entities,
    WindowKey,
    gpui_kit::Entity<crate::shell::WindowRoot>,
    VisualTestContext,
    u64,
) {
    console_drawing(program, view_wire::Node::empty(), &[], cx)
}

fn console_drawing(
    program: &'static str,
    drawn: view_wire::Node,
    declares: &[view_wire::methods::Capability],
    cx: &mut TestAppContext,
) -> (
    Entities,
    WindowKey,
    gpui_kit::Entity<crate::shell::WindowRoot>,
    VisualTestContext,
    u64,
) {
    use crate::shell::PaneMessage;
    use crate::shell::layers::tests::pane;
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, program, 560, drawn);
    crate::runtime::declare_for_test(&app.net.network, program, declares);
    pane(&view, PaneMessage::Select(program), &mut native);
    turn(&app, &mut native);
    let instance = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        layout.panes[layout.focused()].instance
    });
    (app, console, view, native, instance)
}

/// Every seat turned, what they asked for routed, every window drawn and given its next frame, the one
/// `native` stands in too: nested in `native.update` that one is not found, and a card is never told its size.
fn turn(app: &Entities, native: &mut VisualTestContext) {
    for _ in 0..3 {
        app.seats.update(native, |seats, cx| seats.settle(cx));
        native.run_until_parked();
        let handles: Vec<_> = app.windows.read_with(native, |windows, _| {
            windows.handles().values().copied().collect()
        });
        for handle in handles {
            let _ = native.update_window(handle, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.simulate_next_frame(cx);
            });
        }
        native.run_until_parked();
    }
}

/// The pane with `instance`: the window it is in and its seat's entity id.
fn pane_at(app: &Entities, instance: u64, native: &mut VisualTestContext) -> (WindowKey, u64) {
    native.update(|_, cx| {
        let windows = app.windows.read(cx);
        let key = windows
            .by_window()
            .iter()
            .find(|(_, own)| {
                own.desk
                    .read(cx)
                    .get()
                    .panes
                    .iter()
                    .any(|pane| pane.instance == instance)
            })
            .map(|(key, _)| *key)
            .expect("the pane is on a desk");
        let seat = app.seats.read(cx).seat(instance).expect("seated");
        (key, seat.entity_id().as_u64())
    })
}

#[gpui_kit::test]
fn a_view_floats_its_pane_on_top_and_unfloat_puts_it_back(cx: &mut TestAppContext) {
    use crate::runtime::{placement_for_test, viewport_for_test};
    use view_wire::methods::Placement;
    const PROGRAM: &str = "float-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let (_, seat) = pane_at(&app, instance, &mut native);
    assert_eq!(
        placement_for_test(&app.net.network, PROGRAM),
        Placement::default()
    );
    told_above();

    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, carried) = pane_at(&app, instance, &mut native);
    assert_ne!(floated, console, "the pane is in a window of its own");
    assert_eq!(
        carried, seat,
        "the same seat: the view's state went with it"
    );
    assert!(programs(&app, console, &native).is_empty());
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&floated]);
    assert!(on_top(&app, floated, &native), "kept on top");
    assert_eq!(told_above(), [(handle.window_id(), true)]);
    assert_eq!(
        placement_for_test(&app.net.network, PROGRAM),
        Placement {
            floating: true,
            on_top: true
        }
    );
    assert_eq!(
        viewport_for_test(&app.net.network, PROGRAM),
        Some((320., 200.)),
        "the float's size, not 560"
    );

    // the pin: floating already, Keep on Top alone follows
    ask(&app.net.network, PROGRAM, instance, Some(false));
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, floated);
    assert!(!on_top(&app, floated, &native));
    assert_eq!(told_above(), [(handle.window_id(), false)]);
    assert_eq!(
        placement_for_test(&app.net.network, PROGRAM),
        Placement {
            floating: true,
            on_top: false
        },
        "the pin follows"
    );
    // the Window menu's Keep on Top (⌘⇧T) reaches the view too
    app.windows.update(&mut native, |windows, cx| {
        windows.toggle_on_top(floated, cx)
    });
    turn(&app, &mut native);
    assert!(
        placement_for_test(&app.net.network, PROGRAM).on_top,
        "the menu's toggle"
    );

    ask(&app.net.network, PROGRAM, instance, None);
    turn(&app, &mut native);
    let (back, carried) = pane_at(&app, instance, &mut native);
    assert_eq!(back, console, "back on the desk");
    assert_eq!(carried, seat, "the same seat");
    assert_eq!(app.windows.read_with(&native, |w, _| w.handles().len()), 1);
    assert_eq!(
        app.windows.read_with(&native, |w, _| w.float_min(floated)),
        None,
        "the float is forgotten"
    );
    assert_eq!(
        placement_for_test(&app.net.network, PROGRAM),
        Placement::default()
    );
    // a second unfloat does nothing
    ask(&app.net.network, PROGRAM, instance, None);
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, console);
}

#[gpui_kit::test]
fn a_view_is_asked_about_on_the_desk_and_never_in_the_small_window_it_floated(
    cx: &mut TestAppContext,
) {
    const PROGRAM: &str = "float-asks";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    app.net
        .notifications
        .update(&mut native, |notifications, cx| {
            let chain = notifications.chain().to_owned();
            let center = notifications.center().clone();
            center.lock().ask_for_test(&chain, PROGRAM);
            notifications.refresh(cx);
        });
    let asked_in = |window: WindowKey, native: &mut VisualTestContext| {
        let panes = app.windows.read_with(native, |windows, _| {
            windows.own(window).expect("a window").panes.clone()
        });
        let drawn = panes.update(native, |panes, cx| panes.of(instance, cx));
        let asking = drawn.strip.read_with(native, |strip, _| strip.get().asking);
        let grows = (drawn.pane).read_with(native, |pane, _| pane.get().strip_grows);
        assert_eq!(asking, grows, "the strip has the room of the question");
        asking
    };
    turn(&app, &mut native);
    assert!(asked_in(console, &mut native));
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    assert_ne!(floated, console);
    assert!(!asked_in(floated, &mut native));
    ask(&app.net.network, PROGRAM, instance, None);
    turn(&app, &mut native);
    assert!(asked_in(console, &mut native), "back on the desk");
}

/// The float is smaller than a consent card, which cut the screen share question in half there.
#[gpui_kit::test]
fn a_floating_views_consent_card_stands_in_a_dialog_of_its_own(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    const PROGRAM: &str = "float-consent";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    told_above();
    let told = consent::queue(PROGRAM, instance, Default::default()).expect("queued");
    let (asked, _) = consent::front().expect("waits");
    let stands = |native: &mut VisualTestContext| {
        app.windows
            .update(native, |windows, cx| windows.sync_consent(cx));
        turn(&app, native);
        app.windows.read_with(native, |windows, cx| {
            let mut cards = windows.by_window().iter().filter_map(|(key, own)| {
                let shows = own.overlays.read(cx).asking() == Some(asked);
                shows.then_some((*key, own.kind))
            });
            let card = cards.next().expect("a card");
            assert_eq!(cards.next(), None, "one card");
            card
        })
    };
    let (window, kind) = stands(&mut native);
    assert_ne!(window, floated, "the small window has the card");
    assert!(matches!(kind, WindowKind::Dialog(_)), "{kind:?}");
    let dialog = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&window].window_id());
    assert_eq!(told_above(), [(dialog, true)], "or the float covers it");
    ask(&app.net.network, PROGRAM, instance, None);
    turn(&app, &mut native);
    assert_eq!(stands(&mut native).0, console, "back with its view");
    drop(told);
}

#[gpui_kit::test]
fn a_pinned_float_opens_a_link_card_and_its_question_in_a_window_above_it(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, consent, intent_for_test};
    const PROGRAM: &str = "float-link-card";
    let (app, _, _, mut native, instance) = floating_console(PROGRAM, cx);
    app.rail.update(&mut native, |rail, cx| {
        rail.read_off(crate::runtime::Roster::listing(&[PROGRAM]), cx)
    });
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    told_above();
    crate::runtime::seat_compiled_for_test(&app.net.network, PROGRAM, PROGRAM, "");
    intent_for_test(
        &app.net.network,
        PROGRAM,
        instance,
        Intent::OpenCard(format!("duck://{PROGRAM}/room/7")),
    );
    turn(&app, &mut native);
    let (key, overlays, handle) = app.windows.read_with(&native, |windows, _| {
        let (key, own) = windows
            .by_window()
            .iter()
            .find(|(_, own)| own.kind == WindowKind::Dialog(Overlay::Card(0)))
            .expect("link dialog");
        (*key, own.overlays.clone(), windows.handles()[key])
    });
    assert_ne!(key, floated);
    assert!(told_above().contains(&(handle.window_id(), true)));
    let card = overlays.read_with(&native, |it, _| it.card().expect("card"));
    let mut told = consent::queue(PROGRAM, card.instance, Default::default()).expect("queued");
    let (asked, _) = consent::front().expect("waits");
    app.windows
        .update(&mut native, |windows, cx| windows.sync_consent(cx));
    turn(&app, &mut native);
    overlays.read_with(&native, |it, _| {
        assert_eq!(it.asking(), Some(asked));
        assert_eq!(it.card().unwrap().instance, card.instance);
    });
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        futures::FutureExt::now_or_never(told.answer()).flatten(),
        Some(false)
    );
    assert_eq!(pane_at(&app, instance, &mut native).0, floated);
}

fn brought(app: &Entities, key: WindowKey, native: &mut VisualTestContext) {
    app.windows
        .update(native, |windows, cx| windows.raise(key, cx));
    turn(app, native);
}

#[gpui_kit::test]
fn a_view_keeps_no_window_over_the_question_in_front(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    const PROGRAM: &str = "float-covers";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    let float = app.windows.read_with(&native, |windows, _| {
        windows.handles()[&floated].window_id()
    });
    brought(&app, console, &mut native);
    told_above();
    let synced = |native: &mut VisualTestContext| {
        app.windows
            .update(native, |windows, cx| windows.sync_consent(cx));
        turn(&app, native);
    };

    let told = consent::queue("chat", 0, Default::default()).expect("queued");
    synced(&mut native);
    assert_eq!(told_above(), [(float, false)], "it stays over the question");
    assert!(on_top(&app, floated, &native), "the wish itself is gone");

    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    assert_eq!(told_above(), [], "its view put it back over the question");

    brought(&app, floated, &mut native);
    assert_eq!(told_above(), [(float, true)], "a call the person went to");
    brought(&app, console, &mut native);
    assert_eq!(told_above(), [(float, false)], "back at the question");

    let (asked, _) = consent::front().expect("waits");
    consent::answer(asked, false);
    synced(&mut native);
    assert_eq!(told_above(), [(float, true)], "the question went");
    drop(told);
}

#[gpui_kit::test]
fn a_question_in_a_dialog_of_its_own_has_nothing_kept_over_it(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    const PROGRAM: &str = "float-over-dialog";
    let (app, _, _, mut native, instance) = floating_console(PROGRAM, cx);
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    let told = consent::queue(PROGRAM, instance, Default::default()).expect("queued");
    app.windows
        .update(&mut native, |windows, cx| windows.sync_consent(cx));
    turn(&app, &mut native);
    let (dialog, float, card) = app.windows.read_with(&native, |windows, _| {
        let mut own = windows.by_window().iter();
        let (dialog, _) = own
            .find(|(_, own)| matches!(own.kind, WindowKind::Dialog(_)))
            .expect("the question's window");
        let id = |key: &WindowKey| windows.handles()[key].window_id();
        (*dialog, id(&floated), id(dialog))
    });
    told_above();
    brought(&app, dialog, &mut native);
    assert_eq!(told_above(), [(float, false)]);
    assert!(on_top(&app, dialog, &native), "{card:?} is let down too");
    drop(told);
}

#[gpui_kit::test]
fn a_question_is_in_sight_once_no_window_of_ours_lies_ahead_over_it(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    use crate::shell::windows::FRONT_TO_BACK;
    const PROGRAM: &str = "float-ahead";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    native.simulate_resize(size(px(1920.), px(1080.)));
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    let [float, desk] = app.windows.read_with(&native, |windows, _| {
        [floated, console].map(|key| windows.handles()[&key])
    });
    brought(&app, console, &mut native);
    let told = consent::queue("chat", 0, Default::default()).expect("queued");
    app.windows
        .update(&mut native, |windows, cx| windows.sync_consent(cx));
    turn(&app, &mut native);
    assert!(!may_be_covered(&app, console, &mut native));

    for (order, covered, why) in [
        (vec![float, desk], true, "a window manager holds it ahead"),
        (vec![desk, float], false, "it lies behind"),
        (vec![float], true, "the question's place is not told"),
        (vec![desk], false, "it is not on the screen"),
    ] {
        FRONT_TO_BACK.set(Some(order));
        brought(&app, floated, &mut native);
        brought(&app, console, &mut native);
        assert_eq!(may_be_covered(&app, console, &mut native), covered, "{why}");
    }

    FRONT_TO_BACK.set(Some(vec![float, desk]));
    native.simulate_resize(size(px(200.), px(200.)));
    brought(&app, floated, &mut native);
    brought(&app, console, &mut native);
    let covered = may_be_covered(&app, console, &mut native);
    assert!(!covered, "it is ahead and lies beside the question");
    drop(told);
}

#[gpui_kit::test]
fn where_no_window_can_be_let_down_the_others_show_nothing_while_one_asks(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    const PROGRAM: &str = "float-aside";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    app.windows.update(&mut native, |windows, _| {
        windows.compositor_sizes_for_test()
    });
    ask(&app.net.network, PROGRAM, instance, Some(false));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    let handle = (app.windows).read_with(&native, |windows, _| windows.handles()[&floated]);
    let float = VisualTestContext::from_window(handle, &native);
    let shows = |native: &mut VisualTestContext| {
        native.run_until_parked();
        [&float, &*native].map(|window| {
            window.simulate_display_frame();
            window.primitives_shown() > 0
        })
    };
    brought(&app, console, &mut native);
    assert_eq!(shows(&mut native), [true, true]);

    let told = consent::queue("chat", 0, Default::default()).expect("queued");
    let synced = |native: &mut VisualTestContext| {
        app.windows
            .update(native, |windows, cx| windows.sync_consent(cx));
        turn(&app, native);
    };
    synced(&mut native);
    assert_eq!(
        shows(&mut native),
        [false, true],
        "it lies over the question"
    );
    brought(&app, floated, &mut native);
    assert_eq!(shows(&mut native), [true, true], "the person went to it");
    brought(&app, console, &mut native);
    assert_eq!(shows(&mut native), [false, true], "back at the question");
    drop(told);
    synced(&mut native);
    assert_eq!(shows(&mut native), [true, true], "the question went");
}

fn may_be_covered(app: &Entities, key: WindowKey, native: &mut VisualTestContext) -> bool {
    crate::shell::layers::tests::frame(native);
    app.windows.read_with(native, |windows, cx| {
        let drawn = &windows.by_window()[&key].overlay;
        drawn.read(cx).get().question_may_be_covered
    })
}

fn away() -> ducktape_host::backend::NetworkPlace {
    ducktape_host::backend::NetworkPlace {
        network: "away".into(),
        founded: 1,
        genesis: None,
    }
}

fn asks_to_end_away(app: &Entities, native: &mut VisualTestContext) {
    use ducktape_host::teardown::{AccountKeys, Chain, OnChain, Plan, Untold, Walk, Workspace};
    let ends = Chain {
        name: "away".into(),
        founded: 1,
        genesis: None,
    };
    let walk = Walk::new(Plan {
        network: ends.clone(),
        chain: OnChain::Unstarted,
        account: AccountKeys::Unneeded,
        node: Some(Workspace {
            path: "/nodes/away".into(),
            bytes: 1,
            stays: false,
        }),
        places: Vec::new(),
        untold: Untold::default(),
    });
    (app.net.teardown).update(native, |teardown, cx| teardown.seed(ends, walk, cx));
}

#[gpui_kit::test]
fn every_yes_the_app_waits_on_may_be_covered_while_its_window_is_behind(cx: &mut TestAppContext) {
    use super::{Forgets, Overlays, SettingsPage};
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    let (popped, _, _) = crate::shell::layers::tests::pop_out(&app, console, &view, &mut native);
    brought(&app, popped, &mut native);
    let overlays = view.read_with(&native, |root, _| root.overlays());
    let covered = |native: &mut VisualTestContext| may_be_covered(&app, console, native);
    let open = |overlay: Overlay, native: &mut VisualTestContext| {
        overlays.update(native, |overlays, cx| overlays.open(overlay, cx));
    };
    let networks = Overlay::Settings(SettingsPage::Networks);

    for asks_nothing in [Overlay::Spotlight, networks] {
        open(asks_nothing, &mut native);
        assert!(!covered(&mut native), "{asks_nothing:?}");
    }
    open(Overlay::Approve, &mut native);
    assert!(covered(&mut native), "a device let into the account");

    open(networks, &mut native);
    native.update(|_, cx| Overlays::ask_to_forget(&overlays, away(), Forgets::Unopened, cx));
    assert!(covered(&mut native), "a network forgotten");
    native.update(|_, cx| Overlays::show_network(&overlays, Some(away()), cx));
    assert!(!covered(&mut native));

    let from = ducktape_host::backend::SpotlightFrom {
        chain: "away#1".into(),
        network: "away".into(),
        program: "spotlight".into(),
    };
    overlays.update(&mut native, |overlays, cx| overlays.ask_to_use(from, cx));
    assert!(covered(&mut native), "a network's Spotlight taken");
    overlays.update(&mut native, |overlays, cx| _ = overlays.answer_to_use(cx));
    assert!(!covered(&mut native));

    asks_to_end_away(&app, &mut native);
    assert!(covered(&mut native), "a network ended");
    overlays.update(&mut native, |overlays, cx| overlays.close(networks, cx));
    assert!(!covered(&mut native), "none of it is shown");
}

#[gpui_kit::test]
fn a_question_on_the_launchers_screens_may_be_covered_too(cx: &mut TestAppContext) {
    use super::{Forgets, NetworkShown, Screen, SettingsPage};
    use crate::shell::layers::tests::{Seed, open_console};
    let founding = Seed {
        screen: Screen::Founding,
        ..Seed::boot()
    };
    let (app, console, view, mut native) = open_console(founding, cx);
    app.windows.update(&mut native, |windows, cx| {
        windows.open_settings(Some(SettingsPage::About), cx)
    });
    turn(&app, &mut native);
    let settings = popped(&app, console, &native);
    brought(&app, settings, &mut native);
    let overlays = view.read_with(&native, |root, _| root.overlays());
    let covered = |native: &mut VisualTestContext| may_be_covered(&app, console, native);
    assert!(!covered(&mut native));
    let forgets = NetworkShown {
        place: away(),
        forgets: Some(Forgets::Unopened),
    };
    for (asked, waits) in [(Some(forgets), true), (None, false)] {
        overlays.update(&mut native, |overlays, cx| {
            overlays.ask_in_the_launcher(asked, cx)
        });
        assert_eq!(covered(&mut native), waits, "a network forgotten");
    }
    asks_to_end_away(&app, &mut native);
    assert!(covered(&mut native), "a founding given up");
}

#[gpui_kit::test]
fn a_window_stands_on_the_ground_it_is_to_be_drawn_on(cx: &mut TestAppContext) {
    use crate::backend::Appearance;
    use crate::shell::ink::Ink;
    use crate::shell::windows::STANDS_ON;
    const PROGRAM: &str = "float-ground";
    let (app, _, _, mut native, instance) = floating_console(PROGRAM, cx);
    for (mode, dark) in [(Appearance::Light, false), (Appearance::Dark, true)] {
        app.prefs
            .update(&mut native, |prefs, cx| prefs.set_appearance(mode, cx));
        ask(&app.net.network, PROGRAM, instance, Some(true));
        turn(&app, &mut native);
        let (floated, _) = pane_at(&app, instance, &mut native);
        let id = app.windows.read_with(&native, |windows, _| {
            windows.handles()[&floated].window_id()
        });
        let stood = STANDS_ON.with_borrow(|told| {
            let found = told.iter().find(|(window, _)| *window == id);
            found.map(|(_, ground)| *ground)
        });
        let look = native.update(|_, cx| ducktape_host::theme::chosen(cx));
        assert_eq!(stood, Some(Ink::of(look, dark).bg));
        ask(&app.net.network, PROGRAM, instance, None);
        turn(&app, &mut native);
    }
}

/// A view asks any size: its float fits the display it opens on, the
/// view laid out no larger, its minimum no larger than that.
#[gpui_kit::test]
fn a_float_fits_its_display(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test, viewport_for_test};
    const PROGRAM: &str = "float-huge-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let huge = view_wire::methods::Float {
        width: 100_000,
        height: 100_000,
        min_width: 90_000,
        min_height: 90_000,
        on_top: false,
    };
    intent_for_test(&app.net.network, PROGRAM, instance, Intent::Float(huge));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    assert_ne!(floated, console, "it floats");
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&floated]);
    let (bounds, display) = native.update(|_, cx| {
        handle
            .update(cx, |_, window, cx| {
                let display = window.display(cx).expect("a display").visible_bounds();
                (window.bounds(), display)
            })
            .unwrap()
    });
    assert!(
        bounds.size.width <= display.size.width && bounds.size.height <= display.size.height,
        "{bounds:?} past {display:?}"
    );
    let (width, height) = viewport_for_test(&app.net.network, PROGRAM).expect("laid out");
    assert!(width <= f32::from(display.size.width) && height <= f32::from(display.size.height));
    let min = app
        .windows
        .read_with(&native, |windows, _| windows.float_min(floated))
        .expect("floating");
    assert!(min <= f32::from(display.size.width));
}

/// The float's own close button does not end what is in it: the pane
/// goes back on the desk as the window closes. The next float opens where
/// that one was left.
#[gpui_kit::test]
fn closing_a_float_puts_its_pane_back_and_the_next_opens_there(cx: &mut TestAppContext) {
    const PROGRAM: &str = "float-close-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&floated]);
    let mut window = VisualTestContext::from_window(handle, &native);
    let moved = window.update(|window, _| {
        window.resize(size(px(400.), px(282.)));
        window.bounds()
    });
    window.run_until_parked();
    assert!(window.simulate_close(), "the window closes");
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, console, "back");
    // the platform closes it (the test platform only asks)
    window.update(|window, _| window.remove_window());
    turn(&app, &mut native);
    assert_eq!(app.windows.read_with(&native, |w, _| w.handles().len()), 1);

    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (again, _) = pane_at(&app, instance, &mut native);
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&again]);
    let bounds = native.update(|_, cx| handle.update(cx, |_, window, _| window.bounds()).unwrap());
    assert_eq!(bounds, moved, "where the last one was left");
}

/// A pop-out's close closes it, its pane with it: only a float's pane
/// goes back.
#[gpui_kit::test]
fn a_popouts_close_takes_its_pane(cx: &mut TestAppContext) {
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    let before = programs(&app, console, &native).len();
    let (popped, handle, _) =
        crate::shell::layers::tests::pop_out(&app, console, &view, &mut native);
    let mut window = VisualTestContext::from_window(handle, &native);
    assert!(window.simulate_close());
    native.run_until_parked();
    assert_eq!(programs(&app, console, &native).len(), before - 1);
    assert_eq!(programs(&app, popped, &native).len(), 1, "still its own");
}

/// A view popped out by hand floats from its pop-out: the pane moves to
/// the float, and the pop-out, its one pane gone, goes with it.
#[gpui_kit::test]
fn a_float_from_a_popout_leaves_no_empty_window(cx: &mut TestAppContext) {
    const PROGRAM: &str = "float-popout-view";
    let (app, console, view, mut native, instance) = floating_console(PROGRAM, cx);
    let (popped, _, _) = crate::shell::layers::tests::pop_out(&app, console, &view, &mut native);
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, popped);
    let left = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let leaving = left.clone();
    native.update(|_, cx| {
        cx.on_window_closed(move |cx, _| leaving.borrow_mut().push(cx.windows().len()))
            .detach();
    });
    ask(&app.net.network, PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    assert_eq!(
        *left.borrow(),
        [2],
        "the pop-out went before the float stood"
    );
    let (floated, _) = pane_at(&app, instance, &mut native);
    assert!(floated != popped && floated != console);
    let keys: Vec<WindowKey> = app.windows.read_with(&native, |windows, _| {
        windows.handles().keys().copied().collect()
    });
    assert_eq!(keys, [console, floated], "the emptied pop-out went");
}

#[gpui_kit::test]
#[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
fn a_link_a_later_launch_hands_over_reaches_its_pane_whole(cx: &mut TestAppContext) {
    const PROGRAM: &str = "handed-over-link";
    let (app, console) = console(cx);
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    let desk = desk_of(&app, console, cx);
    let (dir, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let first = crate::profile::Launch::default();
    let crate::profile::Claim::Held(profile) =
        crate::profile::claim_at(dir.path(), sockets.path(), &first).unwrap()
    else {
        panic!("the first launch holds the profile");
    };
    let (handed, launches) = std::sync::mpsc::channel();
    let _gateway = profile.serve(move |launch| handed.send(launch).is_ok());
    let token = "launcher-7_TIME4242";
    let later = crate::profile::Launch {
        args: vec![format!("duck://{PROGRAM}/channel-7/thread/42")],
        activation: Some(token.into()),
        notice: None,
    };
    let claim = crate::profile::claim_at(dir.path(), sockets.path(), &later).unwrap();
    assert!(matches!(claim, crate::profile::Claim::HandedOver));
    let launch = launches.recv().unwrap();
    assert_eq!(launch, later);
    app.windows
        .update(cx, |windows, cx| windows.launched(launch, cx));
    cx.run_until_parked();
    let activated = crate::shell::windows::ACTIVATED.with_borrow(|told| told.clone());
    assert_eq!(
        activated.last().map(|(_, told)| told.as_deref()),
        Some(Some(token))
    );
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let pane = &layout.panes[layout.focused()];
    assert_eq!(pane.program(), Some(PROGRAM));
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, pane.instance).as_deref(),
        Some("channel-7/thread/42")
    );
}

#[gpui_kit::test]
fn a_launch_that_becomes_the_app_opens_its_own_link_once_the_desk_is_up(cx: &mut TestAppContext) {
    const PROGRAM: &str = "own-launch-link";
    let (app, console) = console(cx);
    let desk = desk_of(&app, console, cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Connect, cx));
    let args = vec![
        "--flag".to_string(),
        format!("duck://{PROGRAM}/channel-7/thread/42"),
    ];
    app.windows
        .update(cx, |windows, cx| windows.hold_links(args, cx));
    cx.run_until_parked();
    let shows = |cx: &TestAppContext| {
        let layout = desk.read_with(cx, |desk, _| desk.get().clone());
        layout
            .panes
            .iter()
            .any(|pane| pane.program() == Some(PROGRAM))
    };
    assert!(!shows(cx), "opened before the network was in hand");
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let pane = &layout.panes[layout.focused()];
    assert_eq!(
        pane.program(),
        Some(PROGRAM),
        "the launch's own link did not open"
    );
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, pane.instance).as_deref(),
        Some("channel-7/thread/42")
    );
}

#[gpui_kit::test]
fn a_window_closed_while_it_opens_never_shows(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let opened = cx.update(|cx| cx.windows());
    let popped = app.windows.update(cx, |windows, cx| {
        let popped = windows.pop_out(console, 0, None, None, cx).unwrap();
        assert!(!windows.handles().contains_key(&popped));
        windows.set_on_top(popped, true, cx);
        popped
    });
    app.windows
        .update(cx, |windows, cx| windows.close_pane(popped, 0, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), opened, "it showed");
    app.windows.read_with(cx, |windows, _| {
        assert_eq!(windows.by_window().keys().collect::<Vec<_>>(), [&console]);
        assert!(!windows.on_top(popped));
    });
}

#[gpui_kit::test]
fn a_first_launch_ends_its_startup_as_its_console_maps(cx: &mut TestAppContext) {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let token = "first-1_TIME5";
    app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx);
        let launch = crate::profile::Launch {
            args: Vec::new(),
            activation: Some(token.into()),
            notice: None,
        };
        windows.started(None, launch, cx);
    });
    cx.run_until_parked();
    let activated = crate::shell::windows::ACTIVATED.with_borrow(|told| told.clone());
    assert_eq!(
        activated
            .iter()
            .map(|(_, told)| told.as_deref())
            .collect::<Vec<_>>(),
        [Some(token)],
        "the console did not end its launch's startup, once"
    );
}

#[gpui_kit::test]
fn headless_puts_each_program_in_a_window_of_its_own_beside_the_control_center(
    cx: &mut TestAppContext,
) {
    let (app, console) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let desk = size_of(&app, console, cx);
    separate(&app, cx);
    let control_center = app.windows.read_with(cx, |windows, _| windows.console());
    assert_eq!(control_center, Some(console), "the console opened anew");
    assert_eq!(
        size_of(&app, console, cx),
        crate::shell::windows::CONTROL_CENTER
    );
    let holds_no_program = |cx: &mut TestAppContext| {
        assert!(programs(&app, console, cx).is_empty());
    };
    holds_no_program(cx);
    assert_eq!(
        window_count(&app, cx),
        2,
        "chat left for a window of its own"
    );
    let pick = |program, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.select_view(program, &windows.home().clone(), cx)
        });
        cx.run_until_parked();
    };
    pick("files", cx);
    assert_eq!(window_count(&app, cx), 3);
    pick("files", cx);
    assert_eq!(
        window_count(&app, cx),
        3,
        "a program that has a window comes forward, not a second"
    );
    holds_no_program(cx);
    app.windows.update(cx, |windows, cx| {
        windows.open_another("files", &windows.home().clone(), None, cx)
    });
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 4, "⌘↵ opened no second files");
    app.windows.update(cx, |windows, cx| windows.help_asked(cx));
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 5, "Help found no window");
    app.windows
        .update(cx, |windows, cx| windows.open_memory(cx));
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 6, "Memory found no window");
    holds_no_program(cx);
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    cx.run_until_parked();
    let console_back = app.windows.read_with(cx, |windows, _| windows.console());
    assert_eq!(console_back, Some(console), "its desk is another window");
    assert_eq!(size_of(&app, console, cx), desk, "the desk lost its size");
}

#[gpui_kit::test]
fn what_lands_on_the_control_centers_desk_goes_to_a_window_of_its_own(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    ready(&app, cx);
    separate(&app, cx);
    let before = window_count(&app, cx);
    desk_of(&app, console, cx).update(cx, |desk, cx| desk.another("files", cx));
    cx.run_until_parked();
    assert!(programs(&app, console, cx).is_empty());
    assert_eq!(window_count(&app, cx), before + 1);
}

#[gpui_kit::test]
fn a_window_refused_beside_the_control_center_goes_with_its_program_and_is_said_once(
    cx: &mut TestAppContext,
) {
    let (app, console) = console(cx);
    ready(&app, cx);
    separate(&app, cx);
    let refused = popped(&app, console, cx);
    app.windows.update(cx, |windows, cx| {
        windows.did_not_open(refused, &app.session, &"no display", cx)
    });
    cx.run_until_parked();
    let left: Vec<WindowKey> = (app.windows).read_with(cx, |windows, _| {
        windows.by_window().keys().copied().collect()
    });
    assert_eq!(left, [console], "it was tried again");
    assert!(programs(&app, console, cx).is_empty());
}

#[gpui_kit::test]
fn the_control_center_closed_comes_back_with_open_ducktape_and_moves_no_program(
    cx: &mut TestAppContext,
) {
    let (app, console) = console(cx);
    ready(&app, cx);
    separate(&app, cx);
    let programs = window_count(&app, cx) - 1;
    cx.update(|cx| super::windows::close(&app.windows, console, cx));
    cx.run_until_parked();
    let closed = app.windows.read_with(cx, |windows, _| windows.console());
    assert_eq!(closed, None);
    assert_eq!(window_count(&app, cx), programs, "a program's window went");
    app.windows
        .update(cx, |windows, cx| windows.raise_console(cx));
    cx.run_until_parked();
    let back = (app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("the control center");
    assert_eq!(
        size_of(&app, back, cx),
        crate::shell::windows::CONTROL_CENTER
    );
    assert_eq!(window_count(&app, cx), programs + 1);
}

#[gpui_kit::test]
fn the_control_center_is_dragged_no_narrower_than_the_column_and_the_desk_no_narrower_than_itself(
    cx: &mut TestAppContext,
) {
    use crate::shell::windows::{CONTROL_CENTER_LEAST, LEAST, min_size};
    let (app, console) = console(cx);
    ready(&app, cx);
    let least = |cx: &mut TestAppContext| {
        let id = (app.windows).read_with(cx, |windows, _| windows.handles()[&console].window_id());
        LEAST.with_borrow(|told| {
            let last = told.iter().rev().find(|(at, _)| *at == id);
            last.map(|(_, least)| *least)
        })
    };
    separate(&app, cx);
    assert_eq!(least(cx), Some(CONTROL_CENTER_LEAST));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    cx.run_until_parked();
    let desk = min_size(&app.net.network, WindowKind::Console);
    assert_eq!(least(cx), Some(desk));
}

#[gpui_kit::test]
fn the_control_center_is_as_large_as_its_text_and_goes_back_with_it(cx: &mut TestAppContext) {
    use crate::shell::windows::CONTROL_CENTER;
    use ducktape_host::session::TextSize;
    let (app, console) = console(cx);
    ready(&app, cx);
    separate(&app, cx);
    for points in [Some(19), None] {
        let text_size = TextSize::of_points(points);
        cx.update(|cx| cx.set_global(text_size));
        cx.run_until_parked();
        let (is, laid_out) = (size_of(&app, console, cx), CONTROL_CENTER);
        for (is, laid_out) in [(is.width, laid_out.width), (is.height, laid_out.height)] {
            let off = f32::from(is) - f32::from(laid_out) * text_size.scale();
            assert!(off.abs() < 1., "{is:?} for {laid_out:?} at {points:?}");
        }
    }
}

#[gpui_kit::test]
fn headless_brings_up_the_key_step_in_a_console_once_the_seat_locks(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    app.account.update(cx, |account, cx| {
        let key: std::sync::Arc<dyn noded_client::Signer> =
            std::sync::Arc::new(ducktape_host::contract::testing::FakeKey([0xab; 32]));
        account.seat().answer_open(Ok(Some(key)));
        account.seat_moved(cx)
    });
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let control_center = (app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("the control center");
    cx.update(|cx| super::windows::close(&app.windows, control_center, cx));
    cx.run_until_parked();
    app.account.update(cx, |account, cx| account.lock(cx));
    cx.run_until_parked();
    let console = app.windows.read_with(cx, |windows, _| windows.console());
    assert!(console.is_some(), "the key step had no window to show in");
}

#[gpui_kit::test]
fn headless_adding_a_network_shows_its_launcher_in_a_console_and_closing_it_gives_it_back(
    cx: &mut TestAppContext,
) {
    let (app, control_center) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let left = (app.windows).read_with(cx, |windows, _| windows.home().clone());
    let add = ducktape_host::session::NetworkAction::Add;
    (app.windows).update(cx, |windows, cx| windows.act(add, &app.session, cx));
    cx.run_until_parked();
    let (shown, home) = app.windows.read_with(cx, |windows, _| {
        let shown = (windows.console())
            .and_then(|key| windows.own(key))
            .map(|own| own.net.clone());
        (shown, windows.home().clone())
    });
    assert!(home != left, "the network left is still the one selected");
    assert!(
        shown.as_ref() == Some(&home),
        "no console shows the network added"
    );
    let launcher = home
        .screen
        .read_with(cx, |screen, _| *screen.get() != super::Screen::Desk);
    assert!(launcher, "the console does not show the launcher");
    let added = (app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("the added console");
    cx.update(|cx| super::windows::close(&app.windows, added, cx));
    cx.run_until_parked();
    let (console, home) =
        (app.windows).read_with(cx, |windows, _| (windows.console(), windows.home().clone()));
    assert_eq!(
        console,
        Some(control_center),
        "closing the added console took the control center with it"
    );
    assert!(
        home == left,
        "closing the added console did not give the network back"
    );
}

#[gpui_kit::test]
fn headless_spotlight_called_over_another_app_hands_it_back_unless_ours_came_forward(
    cx: &mut TestAppContext,
) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let spotlight = |cx: &mut TestAppContext| {
        let front = app.windows.read_with(cx, |windows, _| windows.front());
        assert_eq!(front, None, "another app is in front");
        let before = keys(cx);
        app.windows
            .update(cx, |windows, cx| windows.show_spotlight(None, cx));
        cx.run_until_parked();
        let key = *keys(cx)
            .iter()
            .find(|key| !before.contains(key))
            .expect("a Spotlight window");
        app.windows
            .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone())
    };
    let handed_back = |cx: &TestAppContext| {
        app.windows
            .read_with(cx, |windows, _| windows.handed_back())
    };
    let overlays = spotlight(cx);
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(
        handed_back(cx),
        1,
        "closed, it gave the other app its turn back"
    );
    let overlays = spotlight(cx);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(
        handed_back(cx),
        1,
        "a window of ours came forward and kept the app"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn search_twice_over_the_console_opens_spotlight_then_closes_it(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    let overlays = app.windows.read_with(cx, |windows, _| {
        let console = windows.console().expect("a console");
        windows.own(console).unwrap().overlays.clone()
    });
    app.windows
        .update(cx, |windows, cx| windows.toggle_spotlight(key, cx));
    cx.run_until_parked();
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Spotlight)
    );
    app.windows
        .update(cx, |windows, cx| windows.toggle_spotlight(key, cx));
    cx.run_until_parked();
    assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
}

/// An open Search lists an act as its view offers it and drops it as the view goes: a press on a row
/// left standing would run nothing.
#[gpui_kit::test]
fn an_open_search_follows_what_the_views_offer(cx: &mut TestAppContext) {
    use super::spotlight::ForTheView;
    use crate::runtime::acts;
    use view_wire::methods::ActOffer;
    const CHAIN: &str = "search-offers-net";
    let (app, key) = console(cx);
    let state = SessionState {
        connected: true,
        chain: CHAIN.into(),
        ..SessionState::default()
    };
    app.session
        .update(cx, |session, cx| session.seed(state, cx));
    app.windows
        .update(cx, |windows, cx| windows.toggle_spotlight(key, cx));
    cx.run_until_parked();
    let drawn = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlay.clone());
    let listed_acts = |cx: &TestAppContext| -> Vec<String> {
        drawn.read_with(cx, |drawn, _| {
            let Some(super::SpotlightList::ByTheView(ForTheView::Found(found))) =
                &drawn.get().spotlight
            else {
                panic!("Search is open");
            };
            let sections = found.sources.iter().flat_map(|source| &source.sections);
            let rows = sections.flat_map(|section| &section.rows);
            rows.filter(|row| matches!(row.spot, super::Spot::Act(_)))
                .map(|row| row.title.as_str().to_owned())
                .collect()
        })
    };
    assert!(listed_acts(cx).is_empty());
    let star = ActOffer {
        key: 1,
        target: "QA".into(),
        name: "Star".into(),
        ..ActOffer::default()
    };
    acts::offer_for_test(CHAIN, 7, "chat", vec![star]);
    cx.run_until_parked();
    assert_eq!(listed_acts(cx), ["Star · QA"]);
    acts::gone(CHAIN, 7);
    cx.run_until_parked();
    assert!(listed_acts(cx).is_empty(), "the act left with its view");
}

#[gpui_kit::test]
fn search_twice_in_headless_opens_the_spotlight_dialog_then_closes_it(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    app.windows
        .update(cx, |windows, cx| windows.toggle_spotlight(key, cx));
    cx.run_until_parked();
    let spotlight = WindowKind::Dialog(Overlay::Spotlight);
    let overlays = app
        .windows
        .read_with(cx, |windows, _| {
            (windows.by_window().values())
                .find(|own| own.kind == spotlight)
                .map(|own| own.overlays.clone())
        })
        .expect("a Spotlight dialog");
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Spotlight)
    );
    app.windows
        .update(cx, |windows, cx| windows.toggle_spotlight(key, cx));
    cx.run_until_parked();
    assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn spotlight_is_one_dialog_however_often_it_is_asked(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let dialogs = |cx: &TestAppContext| {
        let spotlight = crate::shell::WindowKind::Dialog(Overlay::Spotlight);
        app.windows.read_with(cx, |windows, _| {
            (windows.by_window().iter())
                .filter(|(_, own)| own.kind == spotlight)
                .map(|(key, _)| *key)
                .collect::<Vec<_>>()
        })
    };
    app.windows
        .update(cx, |windows, cx| windows.show_spotlight(None, cx));
    cx.run_until_parked();
    let first = dialogs(cx);
    assert_eq!(first.len(), 1, "one Spotlight dialog");
    app.windows
        .update(cx, |windows, cx| windows.show_spotlight(None, cx));
    cx.run_until_parked();
    assert_eq!(
        dialogs(cx),
        first,
        "asked again, the same dialog comes forward"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn headless_spotlight_still_hands_back_after_a_window_of_ours_turned_key_under_it(
    cx: &mut TestAppContext,
) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let before = keys(cx);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    let settings = *keys(cx)
        .iter()
        .find(|key| !before.contains(key))
        .expect("a Settings window");
    let before = keys(cx);
    app.windows
        .update(cx, |windows, cx| windows.show_spotlight(None, cx));
    cx.run_until_parked();
    let spotlight = *keys(cx)
        .iter()
        .find(|key| !before.contains(key))
        .expect("a Spotlight window");
    let (overlays, handle) = app.windows.read_with(cx, |windows, _| {
        (
            windows.own(spotlight).unwrap().overlays.clone(),
            windows.handles()[&settings],
        )
    });
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(
        app.windows
            .read_with(cx, |windows, _| windows.handed_back()),
        1,
        "the window that turned key under Spotlight kept the other app from its turn back"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn headless_spotlight_is_a_window_of_its_own_that_goes_once_closed(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let before = keys(cx);
    app.windows
        .update(cx, |windows, cx| windows.show_spotlight(None, cx));
    cx.run_until_parked();
    let spotlight = *keys(cx)
        .iter()
        .find(|key| !before.contains(key))
        .expect("a Spotlight window");
    let overlays = app.windows.read_with(cx, |windows, _| {
        windows.own(spotlight).unwrap().overlays.clone()
    });
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Spotlight)
    );
    let (root, handle) = app.windows.read_with(cx, |windows, cx| {
        (windows.root(spotlight, cx), windows.handles()[&spotlight])
    });
    let focused = cx
        .update_window(handle, |_, window, cx| {
            let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
            layer.read(cx).field_focused(window, cx)
        })
        .unwrap();
    assert!(focused, "the launcher's field was not focused as it opened");
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(keys(cx), before, "the closed Spotlight's window stayed");
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn headless_spotlight_lists_a_held_program_once_and_is_as_tall_as_its_rows(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let (app, _) = console(cx);
    let on = super::tests::source(|_| {
        Ok(crate::backend::NodeStatus {
            network: "spotlight-held".into(),
            ..super::tests::status(1)
        })
    })
    .0;
    app.session.update(cx, |session, cx| {
        session.connect_through("http://127.0.0.1:3".into(), on, cx)
    });
    cx.run_until_parked();
    for program in ["chat", "files"] {
        crate::runtime::seat_compiled_for_test(&app.net.network, program, program, "");
    }
    listed(&app, &["chat", "files"], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let spotlight = |cx: &mut TestAppContext| {
        let before = keys(cx);
        app.windows
            .update(cx, |windows, cx| windows.show_spotlight(None, cx));
        cx.run_until_parked();
        *keys(cx)
            .iter()
            .find(|key| !before.contains(key))
            .expect("a Spotlight window")
    };
    let rows = |key: WindowKey, cx: &mut TestAppContext| {
        let (root, handle) = app.windows.read_with(cx, |windows, cx| {
            (windows.root(key, cx), windows.handles()[&key])
        });
        cx.update_window(handle, |_, _, cx| {
            let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
            layer.read(cx).rows(cx)
        })
        .unwrap()
    };
    let key = spotlight(cx);
    let program = rows(key, cx)
        .iter()
        .find_map(|row| match row.spot {
            super::Spot::Open(program) => Some(program),
            _ => None,
        })
        .expect("a program to open");
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.select_view(program, &windows.home().clone(), cx)
    });
    cx.run_until_parked();

    let key = spotlight(cx);
    let listed = rows(key, cx);
    let opens: Vec<_> = listed
        .iter()
        .filter(|row| row.spot == super::Spot::Open(program))
        .collect();
    assert_eq!(opens.len(), 1, "{program} listed once: {listed:?}");
    assert!(opens[0].held, "{program}'s window is open: {listed:?}");
    assert!(
        listed
            .iter()
            .filter(|row| row.spot != super::Spot::Open(program))
            .all(|row| !row.held),
        "only {program} holds a window: {listed:?}"
    );

    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let mut native = VisualTestContext::from_window(handle, cx);
    let fit = |native: &mut VisualTestContext| {
        for _ in 0..3 {
            native.run_until_parked();
            native.update(|window, cx| {
                ducktape_host::render::draw_frame(window, cx);
                window.simulate_next_frame(cx);
            });
        }
        let card = native
            .debug_bounds("spotlight")
            .expect("Spotlight's card")
            .size
            .height;
        let told = crate::shell::windows::BOUNDED.with_borrow(|told| {
            told.iter()
                .rev()
                .find(|(window, _)| *window == handle.window_id())
                .map(|(_, size)| size.height)
        });
        (Some(card), told)
    };
    let (card, tall) = fit(&mut native);
    assert_eq!(tall, card, "the window is asked to be as tall as its card");
    assert!(tall <= Some(px(crate::shell::windows::SPOTLIGHT_SIZE.1)));
    native.simulate_input("appearance");
    let (fewer, shorter) = fit(&mut native);
    assert_eq!(shorter, fewer, "the window follows its card");
    assert!(
        shorter < tall,
        "fewer rows, a shorter window: {shorter:?} of {tall:?}"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

/// The window Settings opened in, while one is open.
fn settings_window(windows: &Windows) -> Option<WindowKey> {
    (windows.by_window().iter())
        .find(|(_, own)| own.kind == WindowKind::View(Content::Settings))
        .map(|(key, _)| *key)
}

/// What the Settings window shows, while one is open.
fn settings_shown(app: &Entities, cx: &TestAppContext) -> Option<Overlay> {
    app.windows.read_with(cx, |windows, cx| {
        *windows
            .settings_over(settings_window(windows)?)?
            .read(cx)
            .get()
    })
}

#[gpui_kit::test]
fn settings_opens_in_a_window_of_its_own_on_every_layouts_desk(cx: &mut TestAppContext) {
    use super::SettingsPage;
    use crate::shell::layers::tests::draw_as;
    use crate::shell::layouts::DrawnLayout;
    let (app, key) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let shown = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let console = *windows.own(key)?.overlays.read(cx).get();
            let settings =
                settings_window(windows).and_then(|at| *windows.settings_over(at)?.read(cx).get());
            Some((console, settings))
        })
    };
    let updates = Some(Overlay::Settings(SettingsPage::Updates));
    for layout in [DrawnLayout::Bar, DrawnLayout::Sidebar] {
        draw_as(&app, layout, cx);
        app.windows.update(cx, |windows, cx| {
            windows.open_settings(Some(SettingsPage::Updates), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            shown(cx),
            Some((None, updates)),
            "{layout:?}: Settings did not open in a window of its own"
        );
        let overlays = app.windows.read_with(cx, |windows, _| {
            let at = settings_window(windows).expect("a Settings window");
            windows.settings_over(at).unwrap().clone()
        });
        overlays.update(cx, |it, cx| {
            it.close(Overlay::Settings(SettingsPage::Updates), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            app.windows
                .read_with(cx, |windows, _| settings_window(windows)),
            None,
            "{layout:?}: a closed Settings' window stayed"
        );
    }
}

#[gpui_kit::test]
fn a_settings_window_the_platform_closes_leaves_camera_and_mic(cx: &mut TestAppContext) {
    use super::SettingsPage;
    let (app, _) = console(cx);
    let open = |page: Option<SettingsPage>, cx: &mut TestAppContext| {
        app.windows
            .update(cx, |windows, cx| windows.open_settings(page, cx));
        cx.run_until_parked();
    };
    open(Some(SettingsPage::Devices), cx);
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(SettingsPage::Devices)),
        "its address opens the page with nothing allowed"
    );
    let handle = app.windows.read_with(cx, |windows, _| {
        windows.handles()[&settings_window(windows).expect("a Settings window")]
    });
    let mut window = VisualTestContext::from_window(handle, cx);
    assert!(window.simulate_close(), "Settings lets its window close");
    window.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(settings_shown(&app, cx), None);
    open(None, cx);
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(SettingsPage::Appearance)),
        "Settings reopened on a page its menu does not list"
    );
}

#[gpui_kit::test]
fn settings_follows_the_console_to_the_network_it_moves_to(cx: &mut TestAppContext) {
    use super::SettingsPage;
    let (app, console) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(SettingsPage::About), cx)
    });
    cx.run_until_parked();
    let nets = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            let settings = settings_window(windows).expect("a Settings window");
            let of = |key| windows.own(key).map(|own| own.net.clone());
            (of(console), of(settings))
        })
    };
    let (before, shown) = nets(cx);
    assert!(
        before.is_some() && shown == before,
        "Settings opens on the console's network"
    );
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    let (after, shown) = nets(cx);
    assert!(after != before, "the console moved");
    assert!(shown == after, "Settings follows the console");
}

fn beside_settings(
    program: &'static str,
    cx: &mut TestAppContext,
) -> (Entities, WindowKey, WindowKey, WindowKey) {
    let (app, console) = console(cx);
    listed(&app, &[program], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.another(program, cx));
    let at = desk.read_with(cx, |desk, _| {
        (desk.get().panes.iter())
            .position(|pane| pane.program() == Some(program))
            .expect("its pane")
    });
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, at, None, None, cx)
    });
    cx.run_until_parked();
    let popped = popped(&app, console, cx);
    app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(super::SettingsPage::About), cx)
    });
    cx.run_until_parked();
    let settings = (app.windows)
        .read_with(cx, |windows, _| settings_window(windows))
        .expect("a Settings window");
    (app, console, popped, settings)
}

#[gpui_kit::test]
fn a_network_left_takes_its_views_windows_along_and_leaves_settings(cx: &mut TestAppContext) {
    let (app, console, popped, settings) = beside_settings("left-with-its-network", cx);
    let connected = SessionState {
        connected: true,
        ..SessionState::default()
    };
    app.session.update(cx, |session, cx| {
        session.seed(connected, cx);
        session.disconnect(cx)
    });
    cx.run_until_parked();
    let open = |key| (app.windows).read_with(cx, |windows, _| windows.handles().contains_key(&key));
    assert!(open(console) && open(settings));
    assert!(!open(popped), "the view's window stayed with nothing in it");
    let shown = desk_of(&app, settings, cx).read_with(cx, |desk, _| {
        let panes = desk.get().panes.iter();
        panes.map(|pane| pane.content).collect::<Vec<_>>()
    });
    assert_eq!(shown, [Content::Settings], "Settings' window was emptied");
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(super::SettingsPage::About))
    );
}

#[gpui_kit::test]
fn settings_shows_while_this_devices_key_opens(cx: &mut TestAppContext) {
    let (app, console, popped, settings) = beside_settings("waits-on-its-key", cx);
    app.account.update(cx, |account, cx| {
        let opening = super::AccountState {
            presumed_signed_in: true,
            key: crate::backend::KeySeat::Opening,
            ..account.get().clone()
        };
        account.seed(opening, None, None, cx)
    });
    cx.run_until_parked();
    let waits = |key| {
        app.windows.read_with(cx, |windows, cx| {
            let own = windows.own(key).expect("an open window");
            own.root.read(cx).get().key_step == Some(KeyStep::Opening)
        })
    };
    assert!(
        waits(console) && waits(popped),
        "what is the network's waits"
    );
    assert!(!waits(settings), "Settings asks for a key it doesn't need");
}

fn at_the_key_step(app: &Entities, key: crate::backend::KeySeat, cx: &mut TestAppContext) {
    app.session.update(cx, |session, cx| {
        let on = SessionState {
            network: "home-net".to_owned(),
            ..session.get().clone()
        };
        session.seed(on, cx)
    });
    app.account.update(cx, |account, cx| {
        let seated = super::AccountState {
            key,
            ..account.get().clone()
        };
        account.seed(seated, None, None, cx)
    });
    app.screen.update(cx, |screen, cx| {
        screen.set(super::Screen::Unlock { awaiting: false }, cx)
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_views_window_says_its_network_is_locked_until_the_key_opens(cx: &mut TestAppContext) {
    use crate::backend::KeySeat;
    let (app, _, popped, settings) = beside_settings("locked-with-its-network", cx);
    let locked = KeyStep::Locked {
        network: "home-net".to_owned(),
    };
    for (key, step) in [
        (KeySeat::Locked, Some(locked.clone())),
        (KeySeat::Password, Some(locked)),
        (KeySeat::Opening, Some(KeyStep::Opening)),
        (KeySeat::Open("ada".to_owned()), None),
    ] {
        at_the_key_step(&app, key.clone(), cx);
        let step_in = |window| {
            app.windows.read_with(cx, |windows, cx| {
                let own = windows.own(window).expect("an open window");
                own.root.read(cx).get().key_step.clone()
            })
        };
        assert_eq!(step_in(popped), step, "{key:?}");
        assert_eq!(step_in(settings), None, "Settings needs no key: {key:?}");
    }
}

#[gpui_kit::test]
fn unlock_in_a_views_window_signs_in_at_the_console(cx: &mut TestAppContext) {
    use ducktape_host::ax::natives;
    cx.executor().allow_parking();
    let (app, console, popped, _) = beside_settings("unlocks-at-the-console", cx);
    cx.update(natives::serve);
    at_the_key_step(&app, crate::backend::KeySeat::Locked, cx);
    app.account.update(cx, |account, cx| {
        account.fail(Phrase::as_is("the prompt was cancelled"), cx);
        account.seed_network("", "testkit", "locked-testkit")
    });
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&popped]);
    let mut window = VisualTestContext::from_window(handle, cx);
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    let front = |cx: &TestAppContext| app.windows.read_with(cx, |windows, _| windows.front());
    assert_eq!(front(&window), Some(popped));
    window.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
        let unlock = crate::shell::layers::tests::native(Some("key-opening"), "unlock", window, cx);
        natives::press(&unlock, "click", window, cx).unwrap_or_else(|(_, why)| panic!("{why}"));
    });
    window.run_until_parked();
    assert_eq!(
        front(&window),
        Some(console),
        "a password is typed at the console"
    );
    let account = (app.account).read_with(&window, |account, _| account.get().clone());
    assert!(!account.signer_key().is_empty(), "Unlock opened no key");
    assert!(account.error.is_empty(), "the last try's words stayed");
}

#[gpui_kit::test]
fn account_settings_open_as_a_pane_on_the_console_desk(cx: &mut TestAppContext) {
    const PROGRAM: &str = "account-settings-view";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.open_view(&windows.home().clone(), PROGRAM, Some("account"), cx)
    });
    cx.run_until_parked();
    let desk = desk_of(&app, console, cx);
    let instance = desk.read_with(cx, |desk, _| {
        (desk.get().panes.iter())
            .find(|pane| pane.program() == Some(PROGRAM))
            .map(|pane| pane.instance)
    });
    let instance = instance.expect("a pane on the console's desk");
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, instance).as_deref(),
        Some("account")
    );
    assert_eq!(
        app.windows
            .read_with(cx, |windows, _| settings_window(windows)),
        None,
        "no Settings window opens for it"
    );
}

#[gpui_kit::test]
fn headless_opens_a_views_link_pane_in_a_window_of_its_own(cx: &mut TestAppContext) {
    const PROGRAM: &str = "headless-pane-view";
    let (app, _) = console(cx);
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let link = format!("duck://{PROGRAM}/room/7");
    let windows_of = |cx: &TestAppContext| -> Vec<Vec<u64>> {
        app.windows.read_with(cx, |windows, cx| {
            (windows.by_window().values())
                .filter(|own| own.kind == WindowKind::View(PROGRAM.into()))
                .map(|own| {
                    let panes = &own.desk.read(cx).get().panes;
                    panes.iter().map(|pane| pane.instance).collect()
                })
                .collect()
        })
    };
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&windows.home().clone(), &link, None, cx)
    });
    cx.run_until_parked();
    let first = windows_of(cx);
    let [panes] = first.as_slice() else {
        panic!("one window for the view: {first:?}");
    };
    let asking = panes[0];
    let from = Some((PROGRAM, asking));
    app.windows.update(cx, |windows, cx| {
        windows.open_link_pane(&windows.home().clone(), &link, from, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        windows_of(cx),
        first,
        "the asking window already shows this item"
    );
    let second = format!("duck://{PROGRAM}/room/8");
    app.windows.update(cx, |windows, cx| {
        windows.open_link_pane(&windows.home().clone(), &second, from, cx)
    });
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&windows.home().clone(), &second, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(windows_of(cx).len(), 2);
    app.windows.update(cx, |windows, cx| {
        windows.open_link_aside(
            &windows.home().clone(),
            &format!("duck://{PROGRAM}/room/9"),
            from,
            cx,
        )
    });
    cx.run_until_parked();
    let opened = windows_of(cx);
    assert_eq!(
        opened.len(),
        3,
        "each new pane did not open a window of its own: {opened:?}"
    );
    assert!(
        opened.iter().all(|panes| panes.len() == 1),
        "a new pane joined the asking window: {opened:?}"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn headless_opens_each_dialog_in_a_window_of_its_own_and_each_menu_in_the_control_center(
    cx: &mut TestAppContext,
) {
    use super::{Popover, SettingsPage};
    let (app, control_center) = console(cx);
    app.account.update(cx, |account, cx| {
        let key: std::sync::Arc<dyn noded_client::Signer> =
            std::sync::Arc::new(ducktape_host::contract::testing::FakeKey([0xab; 32]));
        account.seat().answer_open(Ok(Some(key)));
        account.seat_moved(cx);
        let signer = account.signer().to_owned();
        account.resolved("", &signer, Some((7, "ada".into())), cx)
    });
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let dialogs = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let mut open: Vec<(WindowKey, Option<Overlay>)> = windows
                .by_window()
                .iter()
                .filter(|(_, own)| matches!(own.kind, WindowKind::Dialog(_)))
                .map(|(key, own)| (*key, *own.overlays.read(cx).get()))
                .collect();
            open.sort_by_key(|(_, overlay)| format!("{overlay:?}"));
            open
        })
    };
    let shown = |cx: &TestAppContext| -> Vec<Option<Overlay>> {
        dialogs(cx)
            .into_iter()
            .map(|(_, overlay)| overlay)
            .collect()
    };
    let menus = app.windows.read_with(cx, |windows, _| {
        assert_eq!(windows.console(), Some(control_center));
        windows.own(control_center).unwrap().overlays.clone()
    });
    let menu = |cx: &TestAppContext| menus.read_with(cx, |it, _| *it.get());
    let settings = |cx: &TestAppContext| -> Vec<(WindowKey, Option<Overlay>)> {
        app.windows.read_with(cx, |windows, cx| {
            windows
                .by_window()
                .iter()
                .filter(|(_, own)| {
                    let panes = &own.desk.read(cx).get().panes;
                    let alone = panes.len() == 1 && panes[0].content == Content::Settings;
                    alone && own.kind == WindowKind::View(Content::Settings)
                })
                .map(|(key, _)| {
                    let overlays = windows.settings_over(*key).unwrap();
                    (*key, *overlays.read(cx).get())
                })
                .collect()
        })
    };
    app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(SettingsPage::Updates), cx);
        windows.show_account(cx);
    });
    cx.run_until_parked();
    assert_eq!(menu(cx), Some(Overlay::Menu(Popover::Account)));
    app.windows
        .update(cx, |windows, cx| windows.show_notifications(cx));
    cx.run_until_parked();
    assert_eq!(menu(cx), Some(Overlay::Menu(Popover::Notifications)));
    assert!(shown(cx).is_empty(), "a menu opened a window of its own");
    let opened = settings(cx);
    assert_eq!(
        opened.iter().map(|(_, page)| *page).collect::<Vec<_>>(),
        [Some(Overlay::Settings(SettingsPage::Updates))],
        "Settings did not open as a window of its own"
    );
    let window = opened[0].0;
    assert!(
        app.windows
            .read_with(cx, |windows, _| windows.cycled().contains(&window)),
        "the window cycle skips Settings"
    );
    menus.update(cx, |it, cx| {
        it.open(Overlay::Settings(SettingsPage::Notifications), cx)
    });
    cx.run_until_parked();
    assert_eq!(menu(cx), None, "Settings opened over the column");
    assert_eq!(
        settings(cx),
        [(window, Some(Overlay::Settings(SettingsPage::Notifications)))],
        "Settings opened from the bell did not move to the Settings window"
    );
    let settings_overlays = app.windows.read_with(cx, |windows, _| {
        windows.settings_over(window).unwrap().clone()
    });
    settings_overlays.update(cx, |it, cx| {
        it.close(Overlay::Settings(SettingsPage::Notifications), cx)
    });
    cx.run_until_parked();
    assert!(settings(cx).is_empty(), "a closed Settings' window stayed");
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    assert_eq!(
        settings(cx)
            .iter()
            .map(|(_, page)| *page)
            .collect::<Vec<_>>(),
        [Some(Overlay::Settings(SettingsPage::Notifications))],
        "Settings forgot the page it was left on"
    );
    assert!(shown(cx).is_empty());
    app.windows.update(cx, |windows, cx| {
        windows.show_add_device(&windows.home().clone(), cx)
    });
    cx.run_until_parked();
    assert!(shown(cx).contains(&Some(Overlay::Approve)));
    let dialogs: Vec<_> = app.windows.read_with(cx, |windows, _| {
        let held = windows.by_window().values();
        held.map(|own| own.overlays.clone()).collect()
    });
    for dialog in dialogs {
        dialog.update(cx, |it, cx| it.close(Overlay::Approve, cx));
    }
    cx.run_until_parked();
    assert!(
        !shown(cx).contains(&Some(Overlay::Approve)),
        "a closed Add a device's window stayed"
    );
    assert_eq!(menu(cx), None, "a dialog opened over the column too");
    const PROGRAM: &str = "control-link-card";
    let row = r#"[{"menu":"account","route":"invites","card":true,"icon":"icons/user-plus.svg","name":"Invite someone…"}]"#;
    crate::runtime::seat_saying_for_test(
        &app.net.network,
        PROGRAM,
        &[("menus", row), ("name", "Members")],
    );
    listed(&app, &[PROGRAM], cx);
    crate::runtime::seat_compiled_for_test(&app.net.network, PROGRAM, "Members", "");
    app.windows.update(cx, |windows, cx| {
        assert!(windows.open_menu_card(control_center, &app.net, PROGRAM, Some("invites"), cx))
    });
    cx.run_until_parked();
    let cards = shown(cx);
    let [Some(Overlay::Card(id))] = cards.as_slice() else {
        panic!("expected one link card, got {cards:?}")
    };
    assert_eq!(menu(cx), None);
    app.windows
        .update(cx, |windows, cx| assert!(windows.close_card(*id, cx)));
    cx.run_until_parked();
    assert!(shown(cx).is_empty());
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[gpui_kit::test]
fn help_left_in_a_narrow_window_of_its_own_tells_of_the_sidebar_chosen(cx: &mut TestAppContext) {
    use crate::backend::Layout;
    const NARROW: f32 = 480.;
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    let choose = |layout, cx: &mut TestAppContext| {
        app.prefs
            .update(cx, |prefs, cx| prefs.set_layout(layout, cx));
        cx.run_until_parked();
    };
    choose(Layout::Headless, cx);
    app.windows.update(cx, |windows, cx| windows.open_help(cx));
    cx.run_until_parked();
    choose(Layout::Sidebar, cx);
    let (own, handle) = app.windows.read_with(cx, |windows, _| {
        let (key, own) = windows
            .by_window()
            .iter()
            .find(|(_, own)| own.kind == WindowKind::View(Content::Help))
            .expect("Help keeps its window");
        (own.clone(), windows.handles()[key])
    });
    let window = VisualTestContext::from_window(handle, cx);
    window.simulate_resize(size(px(NARROW), px(480.)));
    window.run_until_parked();
    let heard = own.window_width.read_with(cx, |width, _| *width.get());
    assert_eq!(heard, NARROW, "the window's width was not heard");
    let told = own.help.read_with(cx, |help, _| help.get().layout);
    assert_eq!(told, crate::shell::layouts::DrawnLayout::Sidebar);
}

#[gpui_kit::test]
fn headless_moves_what_a_pop_out_header_opens_to_a_dialog_of_its_own(cx: &mut TestAppContext) {
    use super::Popover;
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| windows.open_help(cx));
    cx.run_until_parked();
    let overlays = app.windows.read_with(cx, |windows, _| {
        let (_, own) = windows
            .by_window()
            .iter()
            .find(|(_, own)| own.kind == WindowKind::View(Content::Help))
            .unwrap();
        own.overlays.clone()
    });
    let dialogs = |cx: &TestAppContext| -> Vec<WindowKind> {
        app.windows.read_with(cx, |windows, _| {
            windows
                .by_window()
                .values()
                .map(|own| own.kind)
                .filter(|kind| matches!(kind, WindowKind::Dialog(_)))
                .collect()
        })
    };
    for opened in [Overlay::Approve, Overlay::Network] {
        overlays.update(cx, |it, cx| it.open(opened, cx));
        cx.run_until_parked();
        let left = overlays.read_with(cx, |it, _| *it.get());
        assert_eq!(left, None, "{opened:?} stayed in the pop-out");
        assert!(
            dialogs(cx).contains(&WindowKind::Dialog(opened)),
            "{opened:?} did not open a dialog of its own"
        );
    }
    let menu = Overlay::Menu(Popover::Account);
    overlays.update(cx, |it, cx| it.open(menu, cx));
    cx.run_until_parked();
    let left = overlays.read_with(cx, |it, _| *it.get());
    assert_eq!(left, Some(menu), "the header's own menu left its window");
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
}

#[test]
fn the_window_cycle_steps_round_the_open_windows() {
    let next = super::windows::next_window;
    let order = [WindowKey(1), WindowKey(2), WindowKey(3)];
    assert_eq!(next(&order, WindowKey(3), true), Some(WindowKey(1)));
    assert_eq!(next(&order, WindowKey(2), true), Some(WindowKey(3)));
    assert_eq!(next(&order, WindowKey(1), false), Some(WindowKey(3)));
    assert_eq!(next(&order[..1], WindowKey(1), true), None);
    assert_eq!(next(&order, WindowKey(9), true), None);
}

#[gpui_kit::test]
fn an_outside_link_to_an_item_a_pane_shows_brings_that_pane_forward(cx: &mut TestAppContext) {
    const PROGRAM: &str = "item-link";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| {
        desk.another(PROGRAM, cx);
        desk.another(PROGRAM, cx);
    });
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let shown: Vec<u64> = (layout.panes.iter())
        .filter(|pane| pane.program() == Some(PROGRAM))
        .map(|pane| pane.instance)
        .collect();
    let (general, random) = (shown[0], shown[1]);
    desk.update(cx, |desk, cx| {
        desk.set_item(general, "general".into(), cx);
        desk.set_item(random, "random".into(), cx);
    });
    let at_random = (layout.panes.iter()).position(|pane| pane.instance == random);
    desk.update(cx, |desk, cx| {
        desk.focus(at_random.expect("random's pane"), cx)
    });
    app.windows.update(cx, |windows, cx| {
        windows.open_link(
            &windows.home().clone(),
            &format!("duck://{PROGRAM}/general"),
            None,
            cx,
        )
    });
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    assert_eq!(layout.panes[layout.focused()].instance, general);
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, general).as_deref(),
        Some("general")
    );
    assert_eq!(
        crate::runtime::take_route(&app.net.network, PROGRAM, random),
        None
    );
}

#[gpui_kit::test]
fn a_link_to_a_place_in_an_item_a_pane_shows_opens_there_once_its_view_names_the_item(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::SeatsEvent;
    const PROGRAM: &str = "item-place-link";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 200);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| {
        desk.another(PROGRAM, cx);
        desk.another(PROGRAM, cx);
    });
    cx.run_until_parked();
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let shown: Vec<u64> = (layout.panes.iter())
        .filter(|pane| pane.program() == Some(PROGRAM))
        .map(|pane| pane.instance)
        .collect();
    let (random, general) = (shown[0], shown[1]);
    desk.update(cx, |desk, cx| {
        desk.set_item(random, "random".into(), cx);
        desk.set_item(general, "general".into(), cx);
    });
    crate::runtime::follow_items_for_test(&app.net.network, PROGRAM, random);
    app.windows.update(cx, |windows, cx| {
        windows.open_link(
            &windows.home().clone(),
            &format!("duck://{PROGRAM}/general/4"),
            None,
            cx,
        )
    });
    let asks = crate::runtime::item_asks_for_test(&app.net.network, PROGRAM, random);
    let [(ask, route)] = asks.as_slice() else {
        panic!("the link asks one item, not {asks:?}");
    };
    assert_eq!(route, "general/4");
    let routed = |instance: u64| crate::runtime::take_route(&app.net.network, PROGRAM, instance);
    assert_eq!((routed(random), routed(general)), (None, None));
    let seats = app.windows.read_with(cx, |windows, _| {
        windows.own(console).expect("its window").net.seats.clone()
    });
    let ask = *ask;
    seats.update(cx, |_, cx| {
        cx.emit(SeatsEvent::Item(random, ask, "general".into()))
    });
    cx.run_until_parked();
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    assert_eq!(layout.panes[layout.focused()].instance, general);
    assert_eq!(routed(general).as_deref(), Some("general/4"));
    assert_eq!(routed(random), None);
}

#[gpui_kit::test]
fn a_link_to_an_item_raises_no_pane_of_another_network(cx: &mut TestAppContext) {
    const PROGRAM: &str = "item-link-there";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.another(PROGRAM, cx));
    let (at, there) = desk.read_with(cx, |desk, _| {
        let layout = desk.get();
        let at = (layout.panes.iter())
            .position(|pane| pane.program() == Some(PROGRAM))
            .expect("its pane");
        (at, layout.panes[at].instance)
    });
    desk.update(cx, |desk, cx| desk.set_item(there, "general".into(), cx));
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, at, None, None, cx)
    });
    cx.run_until_parked();
    let popped_key = popped(&app, console, cx);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    let old = app.windows.read_with(cx, |windows, _| {
        (windows.own(popped_key)).map(|own| own.net.network.clone())
    });
    let old = old.expect("the other network's window stays");
    app.windows.update(cx, |windows, cx| {
        windows.open_link(
            &windows.home().clone(),
            &format!("duck://{PROGRAM}/general"),
            None,
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(crate::runtime::take_route(&old, PROGRAM, there), None);
}

#[gpui_kit::test]
fn a_new_window_opens_on_the_network_of_the_window_that_asked(cx: &mut TestAppContext) {
    const PROGRAM: &str = "another-there";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.another(PROGRAM, cx));
    let at = desk.read_with(cx, |desk, _| {
        (desk.get().panes.iter())
            .position(|pane| pane.program() == Some(PROGRAM))
            .expect("its pane")
    });
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, at, None, None, cx)
    });
    cx.run_until_parked();
    let there = popped(&app, console, cx);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let (before, handle) = app.windows.read_with(cx, |windows, _| {
        assert!(windows.headless(), "the layout is headless");
        let before: Vec<WindowKey> = windows.by_window().keys().copied().collect();
        (before, windows.handles()[&there])
    });
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(crate::shell::keys::NewWindow), cx)
    })
    .expect("the window that asks");
    cx.run_until_parked();
    let (asked, opened, home) = app.windows.read_with(cx, |windows, _| {
        let opened = (windows.by_window().iter())
            .find(|(key, _)| !before.contains(key))
            .map(|(_, own)| own.net.clone());
        let asked = windows.own(there).map(|own| own.net.clone());
        (asked, opened, windows.home().clone())
    });
    let opened = opened.expect("a new window");
    assert!(
        asked.as_ref() == Some(&opened),
        "the new window is not on the network of the window that asked"
    );
    assert!(opened != home, "the new window took the selected network");
}

#[gpui_kit::test]
fn a_pane_that_moves_keeps_its_item_and_title_yet_holds_it_no_more_until_its_new_place_is_answered(
    cx: &mut TestAppContext,
) {
    const PROGRAM: &str = "item-moves";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.another(PROGRAM, cx));
    let pane = desk.read_with(cx, |desk, _| {
        let layout = desk.get();
        (layout.panes.iter())
            .find(|pane| pane.program() == Some(PROGRAM))
            .expect("its pane")
            .instance
    });
    let named = |cx: &mut TestAppContext| {
        desk.read_with(cx, |desk, _| {
            let layout = desk.get();
            let shown = (layout.panes.iter())
                .find(|shown| shown.instance == pane)
                .expect("its pane");
            let item = shown.item.clone().unwrap_or_default();
            let title = shown.title().unwrap_or_default().to_owned();
            let held = ["general", "random"].map(|item| shown.holds(PROGRAM, item));
            (item, title, held)
        })
    };
    let told = |item: &str, title: &str, held| (item.to_owned(), title.to_owned(), held);
    desk.update(cx, |desk, cx| {
        desk.set_showing(pane, "general".into(), cx);
        desk.set_item(pane, "general".into(), cx);
        desk.say_title(pane, "#general".into(), cx);
        desk.turned(pane, cx);
    });
    let at_general = told("general", "#general", [true, false]);
    assert_eq!(named(cx), at_general);
    desk.update(cx, |desk, cx| {
        desk.say_title(pane, "#random".into(), cx);
        desk.say_title(pane, "#general".into(), cx);
        desk.turned(pane, cx);
    });
    assert_eq!(named(cx), at_general);
    desk.update(cx, |desk, cx| {
        desk.say_title(pane, "#random".into(), cx);
        desk.set_showing(pane, "random".into(), cx);
        desk.turned(pane, cx);
    });
    assert_eq!(named(cx), told("general", "#general", [false, false]));
    desk.update(cx, |desk, cx| {
        desk.set_item(pane, "random".into(), cx);
        desk.turned(pane, cx);
    });
    let at_random = told("random", "#random", [false, true]);
    assert_eq!(named(cx), at_random);
    desk.update(cx, |desk, cx| desk.set_showing(pane, "random".into(), cx));
    assert_eq!(named(cx), at_random);
}

#[gpui_kit::test]
fn a_panes_strip_stays_for_a_thread_of_its_room_and_changes_once_for_another_room(
    cx: &mut TestAppContext,
) {
    use crate::runtime::{Intent, follow_items_for_test, intent_for_test, item_asks_for_test};
    use std::cell::RefCell;
    use std::rc::Rc;
    const CHAT: &str = "strip-rooms";
    let (app, console, _, mut native, chat) = floating_console(CHAT, cx);
    follow_items_for_test(&app.net.network, CHAT, chat);
    let strip = app.windows.read_with(&native, |windows, _| {
        windows.own(console).expect("the console").panes.clone()
    });
    let strip = strip.update(&mut native, |panes, cx| panes.of(chat, cx).strip);
    let unnamed = (Vec::new(), None);
    let lines = Rc::new(RefCell::new(vec![unnamed.clone()]));
    let _seen = native.update(|_, cx| {
        let lines = lines.clone();
        cx.observe(&strip, move |strip, cx| {
            let strip = strip.read(cx).get();
            let line = (strip.within.clone(), strip.title.clone());
            let mut lines = lines.borrow_mut();
            if lines.last() != Some(&line) {
                lines.push(line);
            }
        })
    });
    let says = |said: Vec<Intent>, native: &mut VisualTestContext| {
        for intent in said {
            intent_for_test(&app.net.network, CHAT, chat, intent);
        }
        turn(&app, native);
    };
    let names = |route: &str, item: &str, native: &mut VisualTestContext| {
        let asks = item_asks_for_test(&app.net.network, CHAT, chat).into_iter();
        let newest = asks.filter(|(_, asked)| asked == route).max();
        let (ask, _) = newest.expect("the host asks which room it is");
        says(vec![Intent::Item(ask, item.into())], native);
    };
    let filed = |room: &str, folder: &str| view_wire::methods::Trail {
        program: CHAT.into(),
        item: room.into(),
        within: vec![folder.into()],
    };
    let line = |folder: &str, title: &str| (vec![folder.to_owned()], Some(title.to_owned()));
    says(
        vec![
            Intent::Trails(vec![
                filed("help", "engineering"),
                filed("random", "design"),
            ]),
            Intent::Title("#help".into()),
            Intent::Showing("help".into()),
        ],
        &mut native,
    );
    names("help", "help", &mut native);
    let in_help = [unnamed, line("engineering", "#help")];
    assert_eq!(*lines.borrow(), in_help);
    for place in ["help/4", "help"] {
        says(vec![Intent::Showing(place.into())], &mut native);
        names(place, "help", &mut native);
        assert_eq!(*lines.borrow(), in_help, "it went to {place}");
    }
    says(
        vec![
            Intent::Title("#random".into()),
            Intent::Showing("random".into()),
        ],
        &mut native,
    );
    assert_eq!(*lines.borrow(), in_help, "which room it is, is asked");
    names("random", "random", &mut native);
    assert_eq!(lines.borrow()[2..], [line("design", "#random")]);
}

#[gpui_kit::test]
fn folders_that_come_after_a_windows_title_do_not_move_it_and_are_cut_before_it(
    cx: &mut TestAppContext,
) {
    use crate::runtime::{Intent, follow_items_for_test, intent_for_test, item_asks_for_test};
    const PAGES: &str = "strip-folders";
    const TITLE: &str = "Fix the search page on a phone";
    const FOLDERS: &str = "design / launch";
    let (app, _, _, mut native, pages) = floating_console(PAGES, cx);
    follow_items_for_test(&app.net.network, PAGES, pages);
    let says = |intent: Intent, native: &mut VisualTestContext| {
        intent_for_test(&app.net.network, PAGES, pages, intent);
        turn(&app, native);
    };
    let drawn = |said: &str, native: &mut VisualTestContext| {
        native.update(|window, _| {
            let painted = window.painted_words();
            let mut painted = painted.map(|(words, at)| (words.to_string(), at));
            let found = painted.find(|(words, _)| words == said);
            found.map(|(_, at)| at)
        })
    };
    let filed = view_wire::methods::Trail {
        program: PAGES.into(),
        item: "fix".into(),
        within: vec!["design".into(), "launch".into()],
    };

    says(Intent::Showing("fix".into()), &mut native);
    let asked = item_asks_for_test(&app.net.network, PAGES, pages);
    let (ask, _) = asked
        .into_iter()
        .max()
        .expect("the host asks which item it is");
    says(Intent::Item(ask, "fix".into()), &mut native);
    says(Intent::Trails(vec![filed.clone()]), &mut native);
    assert_eq!(
        drawn(FOLDERS, &mut native),
        None,
        "its title is not said yet"
    );
    says(Intent::Trails(Vec::new()), &mut native);
    says(Intent::Title(TITLE.into()), &mut native);
    let title = drawn(TITLE, &mut native).expect("the title");
    says(Intent::Trails(vec![filed.clone()]), &mut native);
    let after = drawn(TITLE, &mut native);
    assert_eq!(after, Some(title), "the folders moved the title");
    let folders = drawn(FOLDERS, &mut native).expect("the folders");
    assert!(folders.left() > title.right(), "{folders:?} {title:?}");

    let letter = title.size.width / TITLE.len() as f32;
    let room = folders.right() - title.left();
    let leaves = |left: f32| "x".repeat(((room - px(left)) / letter) as usize);
    let long = leaves(50.);
    says(Intent::Trails(Vec::new()), &mut native);
    says(Intent::Title(long.clone()), &mut native);
    let whole = drawn(&long, &mut native).expect("the title");
    says(Intent::Trails(vec![filed]), &mut native);
    let after = drawn(&long, &mut native);
    assert_eq!(after, Some(whole), "the folders took room from the title");
    let cut = drawn(FOLDERS, &mut native).expect("the folders");
    assert!(cut.size.width < px(60.), "{cut:?}");

    let longer = leaves(-60.);
    says(Intent::Title(longer.clone()), &mut native);
    let title = drawn(&longer, &mut native).expect("the title");
    assert!(title.right() <= folders.right(), "{title:?}");
    assert_eq!(drawn(FOLDERS, &mut native), None, "the names left no room");
}

fn a_screen_read_still() -> view_wire::Node {
    use gpui_kit::Styled as _;
    let is_busy = view_wire::Interactivity {
        aria: view_wire::Aria {
            busy: true,
            ..Default::default()
        },
        ..Default::default()
    };
    view_wire::Node::Container(view_wire::ContainerNode {
        id: Some(view_wire::ElementIdWire::Name("read-still".into())),
        style: crate::render::test_style(gpui_kit::div().size_full().style().clone()),
        interactivity: Some(Box::new(is_busy)),
        children: Vec::new(),
    })
}

#[gpui_kit::test]
fn a_tab_a_link_opens_is_called_by_its_program_only_once_its_name_is_a_wait(
    cx: &mut TestAppContext,
) {
    use crate::runtime::{Intent, intent_for_test};
    use std::time::Duration;
    const ROOMS: &str = "strip-named-once";
    let (app, console, _, mut native, beside) = floating_console(ROOMS, cx);
    listed(&app, &[ROOMS], &mut native);
    turn(&app, &mut native);
    let desk = desk_of(&app, console, &native);
    let panes = app.windows.read_with(&native, |windows, _| {
        windows.own(console).expect("the console").panes.clone()
    });
    let strip = panes.update(&mut native, |panes, cx| panes.of(beside, cx).strip);
    let program = strip.read_with(&native, |strip, _| strip.get().label.to_string());
    let opens = |room: &str, native: &mut VisualTestContext| {
        let link = format!("duck://{ROOMS}/{room}");
        app.windows.update(native, |windows, cx| {
            let from = Some((ROOMS, beside));
            windows.open_link_pane(&windows.home().clone(), &link, from, cx)
        });
        turn(&app, native);
        crate::runtime::seat_drawing_for_test(&app.net.network, ROOMS, 560, a_screen_read_still());
        turn(&app, native);
        let opened = desk.read_with(native, |desk, _| {
            let layout = desk.get();
            layout.panes[layout.focused()].instance
        });
        assert_ne!(opened, beside, "a pane of its own");
        opened
    };
    let says = |words: &str, native: &mut VisualTestContext| {
        native.update(|window, _| {
            let painted = window.painted_words().map(|(said, _)| said.to_string());
            painted.filter(|said| said == words).count()
        })
    };
    let others = says(&program, &mut native);
    assert!(others > 0, "the tab beside it goes by its program");

    let named = opens("general", &mut native);
    let tells = |said: Intent, native: &mut VisualTestContext| {
        intent_for_test(&app.net.network, ROOMS, named, said);
        turn(&app, native);
    };
    assert_eq!(
        says(&program, &mut native),
        others,
        "its name is on its way"
    );
    tells(Intent::Title(String::new()), &mut native);
    tells(Intent::Showing("general".into()), &mut native);
    assert_eq!(
        says(&program, &mut native),
        others,
        "its name is being read"
    );
    tells(Intent::Title("#general".into()), &mut native);
    ducktape_host::frames::deliver(&mut native, Duration::from_millis(400));
    turn(&app, &mut native);
    assert_eq!(says("#general", &mut native), 1);
    assert_eq!(says(&program, &mut native), others);

    opens("random", &mut native);
    ducktape_host::frames::deliver(&mut native, Duration::from_millis(150));
    turn(&app, &mut native);
    assert_eq!(says(&program, &mut native), others, "not a wait yet");
    ducktape_host::frames::deliver(&mut native, Duration::from_millis(400));
    turn(&app, &mut native);
    assert_eq!(says(&program, &mut native), others + 1, "a wait, and said");
}

/// Whichever way a link opens one: on the desk, in a tab in front, in a window of its own, aside.
#[gpui_kit::test]
fn every_pane_a_link_opens_waits_for_the_name_of_its_thing(cx: &mut TestAppContext) {
    const ROOMS: &str = "link-named-once";
    let (app, console) = console(cx);
    listed(&app, &[ROOMS], cx);
    let link = format!("duck://{ROOMS}/general");
    let waits = |key: WindowKey, cx: &TestAppContext| {
        desk_of(&app, key, cx).read_with(cx, |desk, _| {
            let rooms = desk.get().panes.iter();
            let rooms = rooms.filter(|pane| pane.program() == Some(ROOMS));
            rooms.map(|pane| pane.name_is_out()).collect::<Vec<_>>()
        })
    };
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&windows.home().clone(), &link, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(waits(console, cx), [true], "on the desk");
    app.windows.update(cx, |windows, cx| {
        windows.open_link_pane(
            &windows.home().clone(),
            &format!("duck://{ROOMS}/pane"),
            None,
            cx,
        )
    });
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.open_link_window(
            &windows.home().clone(),
            &format!("duck://{ROOMS}/window"),
            None,
            cx,
        )
    });
    cx.run_until_parked();
    let window = popped(&app, console, cx);
    assert_eq!(waits(window, cx), [true], "in a window of its own");
    app.windows.update(cx, |windows, cx| {
        windows.open_link_aside(
            &windows.home().clone(),
            &format!("duck://{ROOMS}/aside"),
            None,
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(waits(console, cx), [true; 3], "in panes of their own");
}

#[gpui_kit::test]
fn a_title_sent_before_its_showing_in_one_turn_names_the_new_item_not_the_old(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::SeatsEvent;
    let (app, key) = console(cx);
    let (seats, chain) = app.windows.read_with(cx, |windows, cx| {
        let net = &windows.own(key).expect("its window").net;
        (net.seats.clone(), net.session.read(cx).get().chain.clone())
    });
    let instance = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let mut heard = crate::runtime::slot::hear_opened(&chain);
    let mut turn = |said: Vec<SeatsEvent>, cx: &mut TestAppContext| {
        seats.update(cx, |_, cx| {
            for event in said {
                cx.emit(event);
            }
            cx.emit(SeatsEvent::Turned(instance));
        });
        cx.run_until_parked();
        std::iter::from_fn(|| heard.try_recv().ok())
            .map(|opened| opened.showing)
            .filter(|opened| u64::from(opened.window) == key.0)
            .map(|opened| (opened.item, opened.title, opened.retitled, opened.before))
            .collect::<Vec<_>>()
    };
    let place = |title: &str, route: &str| {
        vec![
            SeatsEvent::Title(instance, title.into()),
            SeatsEvent::Showing(instance, route.into()),
        ]
    };
    let told = |item: &str, title: &str, retitled, before: &str| {
        (
            item.to_owned(),
            title.to_owned(),
            retitled,
            before.to_owned(),
        )
    };
    assert_eq!(turn(place("#a", "a"), cx), [told("a", "#a", false, "")]);
    assert_eq!(
        turn(place("#b", "b"), cx),
        [told("b", "#b", false, "a")],
        "the title names b, never a's row, and the pane showed a before"
    );
    assert_eq!(
        turn(vec![SeatsEvent::Title(instance, "#b2".into())], cx),
        [told("b", "#b2", true, "")]
    );
}

#[gpui_kit::test]
fn only_the_change_a_tagged_open_made_names_its_opener(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    let (app, key) = console(cx);
    let (seats, chain) = app.windows.read_with(cx, |windows, cx| {
        let net = &windows.own(key).expect("its window").net;
        (net.seats.clone(), net.session.read(cx).get().chain.clone())
    });
    let instance = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let mut from = crate::runtime::slot::hear_opened(&chain);
    let mut turn = |route: &str, cx: &mut TestAppContext| {
        seats.update(cx, |_, cx| {
            cx.emit(SeatsEvent::Title(instance, format!("#{route}")));
            cx.emit(SeatsEvent::Showing(instance, route.into()));
            cx.emit(SeatsEvent::Turned(instance));
        });
        cx.run_until_parked();
        std::iter::from_fn(|| from.try_recv().ok())
            .filter(|opened| u64::from(opened.showing.window) == key.0)
            .map(|opened| (opened.showing.item, opened.origin))
            .collect::<Vec<_>>()
    };
    app.windows.update(cx, |windows, _| {
        windows.opened_by_for_test(instance, Some("a"), 5)
    });
    assert_eq!(
        turn("a", cx),
        [("a".to_owned(), Some(5))],
        "the pane's first change is the tagged open's"
    );
    assert_eq!(
        turn("b", cx),
        [("b".to_owned(), None)],
        "a later change of the same pane is another open's"
    );
}

#[gpui_kit::test]
fn a_tagged_open_names_its_opener_on_its_items_opening_past_what_the_view_shows_first(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::SeatsEvent;
    let (app, key) = console(cx);
    let (seats, chain) = app.windows.read_with(cx, |windows, cx| {
        let net = &windows.own(key).expect("its window").net;
        (net.seats.clone(), net.session.read(cx).get().chain.clone())
    });
    let instance = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let mut from = crate::runtime::slot::hear_opened(&chain);
    let mut turn = |route: &str, cx: &mut TestAppContext| {
        seats.update(cx, |_, cx| {
            cx.emit(SeatsEvent::Title(instance, format!("#{route}")));
            cx.emit(SeatsEvent::Showing(instance, route.into()));
            cx.emit(SeatsEvent::Turned(instance));
        });
        cx.run_until_parked();
        std::iter::from_fn(|| from.try_recv().ok())
            .filter(|opened| u64::from(opened.showing.window) == key.0)
            .map(|opened| (opened.showing.item, opened.origin))
            .collect::<Vec<_>>()
    };
    app.windows.update(cx, |windows, _| {
        windows.opened_by_for_test(instance, Some("a"), 5)
    });
    assert_eq!(
        turn("inbox", cx),
        [("inbox".to_owned(), None)],
        "what the view shows while the opened item loads is not the open's"
    );
    assert_eq!(
        turn("a", cx),
        [("a".to_owned(), Some(5))],
        "the opened item's opening names its opener"
    );
    assert_eq!(turn("b", cx), [("b".to_owned(), None)], "once");
}

#[gpui_kit::test]
fn a_tagged_open_names_its_opener_once_the_view_names_its_item(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    const PROGRAM: &str = "item-named-later";
    let (app, key) = console(cx);
    listed(&app, &[PROGRAM], cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 200);
    let desk = desk_of(&app, key, cx);
    desk.update(cx, |desk, cx| desk.another(PROGRAM, cx));
    cx.run_until_parked();
    let instance = desk.read_with(cx, |desk, _| {
        let panes = &desk.get().panes;
        let pane = panes.iter().find(|pane| pane.program() == Some(PROGRAM));
        pane.expect("its pane").instance
    });
    crate::runtime::follow_items_for_test(&app.net.network, PROGRAM, instance);
    let (seats, chain) = app.windows.read_with(cx, |windows, cx| {
        let net = &windows.own(key).expect("its window").net;
        (net.seats.clone(), net.session.read(cx).get().chain.clone())
    });
    let mut from = crate::runtime::slot::hear_opened(&chain);
    let mut turn = |said: Vec<SeatsEvent>, cx: &mut TestAppContext| {
        seats.update(cx, |_, cx| {
            for event in said {
                cx.emit(event);
            }
            cx.emit(SeatsEvent::Turned(instance));
        });
        cx.run_until_parked();
        std::iter::from_fn(|| from.try_recv().ok())
            .filter(|opened| u64::from(opened.showing.window) == key.0)
            .map(|opened| (opened.showing.item, opened.origin))
            .collect::<Vec<_>>()
    };
    let named = |route: &str| {
        let asks = crate::runtime::item_asks_for_test(&app.net.network, PROGRAM, instance);
        let ask = (asks.iter()).find(|(_, asked)| asked == route);
        SeatsEvent::Item(instance, ask.expect("its ask").0, route.into())
    };
    let showing = |route: &str| SeatsEvent::Showing(instance, route.into());
    let told = |item: &str, origin: Option<u64>| [(item.to_owned(), origin)];
    app.windows.update(cx, |windows, _| {
        windows.opened_by_for_test(instance, Some("a"), 5)
    });
    assert!(
        turn(vec![showing("a")], cx).is_empty(),
        "nothing is told before the view names the item"
    );
    assert_eq!(
        turn(vec![named("a")], cx),
        told("a", Some(5)),
        "the change the tagged open made names its opener once its item is named"
    );
    app.windows.update(cx, |windows, _| {
        windows.opened_by_for_test(instance, Some("b"), 6)
    });
    assert!(turn(vec![showing("b")], cx).is_empty());
    assert!(turn(vec![showing("c")], cx).is_empty());
    assert_eq!(
        turn(vec![named("b"), named("c")], cx),
        told("c", None),
        "an untagged change that supersedes the tagged one is not the opener's"
    );
}

mod arriving;
mod busy_view;
mod new_tab;
mod scenarios;

#[gpui_kit::test]
fn a_close_from_the_sidebar_closes_its_item_in_every_window_of_the_network(
    cx: &mut TestAppContext,
) {
    use crate::runtime::{Intent, follow_items_for_test, intent_for_test, item_asks_for_test};
    use ducktape_host::session::SeatsEvent;
    const PROGRAM: &str = "close-everywhere";
    const ROUTE: &str = "room/9/thread/4";
    const ITEM: &str = "room/9";
    let (app, console, _, mut native, _) = floating_console(PROGRAM, cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    app.windows.update(&mut native, |windows, cx| {
        windows.open_link_window(
            &windows.home().clone(),
            &format!("duck://{PROGRAM}/{ROUTE}"),
            None,
            cx,
        )
    });
    turn(&app, &mut native);
    let second = popped(&app, console, &native);
    desk_of(&app, second, &native).update(&mut native, |desk, cx| desk.resize(DESK, cx));
    turn(&app, &mut native);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 560);
    turn(&app, &mut native);
    let (seats, sidebar) = app.windows.read_with(&native, |windows, _| {
        let own = windows.own(console).expect("the console");
        (own.net.seats.clone(), own.sidebar.clone())
    });
    let pane_in = |key: WindowKey, native: &VisualTestContext| {
        let open = app
            .windows
            .read_with(native, |windows, _| windows.own(key).is_some());
        open.then(|| {
            desk_of(&app, key, native).read_with(native, |desk, _| {
                (desk.get().panes.iter())
                    .find(|pane| pane.program() == Some(PROGRAM))
                    .map(|pane| (pane.instance, pane.item.clone()))
            })
        })
        .flatten()
    };
    let shown = [console, second].map(|key| pane_in(key, &native).expect("its pane").0);
    for instance in shown {
        follow_items_for_test(&app.net.network, PROGRAM, instance);
        intent_for_test(
            &app.net.network,
            PROGRAM,
            instance,
            Intent::Showing(ROUTE.into()),
        );
    }
    turn(&app, &mut native);
    for instance in shown {
        let asks = item_asks_for_test(&app.net.network, PROGRAM, instance);
        let [(ask, route)] = asks.as_slice() else {
            panic!("pane {instance} was asked {asks:?}");
        };
        assert_eq!(route, ROUTE);
        intent_for_test(
            &app.net.network,
            PROGRAM,
            instance,
            Intent::Item(*ask, ITEM.into()),
        );
    }
    turn(&app, &mut native);
    let held = [console, second].map(|key| pane_in(key, &native).and_then(|(_, item)| item));
    assert_eq!(
        held,
        [Some(ITEM.into()), Some(ITEM.into())],
        "both panes hold the answered item, not the route"
    );
    native.update(|_, cx| {
        sidebar.update(cx, |slot, cx| slot.seat(Some("sidebar"), cx));
        let slotted = sidebar
            .read(cx)
            .hosted()
            .expect("a seated sidebar")
            .instance;
        let item = view_wire::methods::SlotItem {
            program: PROGRAM.into(),
            item: ITEM.into(),
        };
        seats.update(cx, |_, cx| cx.emit(SeatsEvent::CloseItem(slotted, item)));
    });
    native.run_until_parked();
    assert_eq!(
        pane_in(console, &native),
        None,
        "the console still shows the item"
    );
    assert_eq!(
        pane_in(second, &native),
        None,
        "the second window still shows the item"
    );
}

#[gpui_kit::test]
fn a_link_to_a_place_in_the_item_a_covered_pane_shows_raises_that_pane(cx: &mut TestAppContext) {
    use crate::runtime::{
        Intent, follow_items_for_test, intent_for_test, item_asks_for_test, take_route,
    };
    const CHAT: &str = "covered-chat";
    const PAGES: &str = "front-pages";
    let (app, console, _, mut native, chat) = floating_console(CHAT, cx);
    crate::runtime::seat_for_test(&app.net.network, PAGES, 560);
    let roster = crate::runtime::Roster::listing(&[CHAT, PAGES]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    follow_items_for_test(&app.net.network, CHAT, chat);
    intent_for_test(
        &app.net.network,
        CHAT,
        chat,
        Intent::Showing("room/1".into()),
    );
    turn(&app, &mut native);
    let asks = item_asks_for_test(&app.net.network, CHAT, chat);
    let [(ask, _)] = asks.as_slice() else {
        panic!("the chat pane was asked {asks:?}");
    };
    intent_for_test(
        &app.net.network,
        CHAT,
        chat,
        Intent::Item(*ask, "room/1".into()),
    );
    turn(&app, &mut native);
    let desk = desk_of(&app, console, &native);
    desk.update(&mut native, |desk, cx| {
        desk.another(PAGES, cx);
    });
    turn(&app, &mut native);
    let covered = desk.read_with(&native, |desk, _| {
        let layout = desk.get();
        let at = (layout.panes.iter()).position(|pane| pane.instance == chat);
        at.is_some_and(|at| layout.covered(at))
    });
    assert!(covered, "the pages pane is over the chat pane");
    for (from, place) in [("sidebar", "room/1/2"), (PAGES, "room/1/3")] {
        app.windows.update(&mut native, |windows, cx| {
            windows.open_link(
                &windows.home().clone(),
                &format!("duck://{CHAT}/{place}"),
                Some((from, 1)),
                cx,
            )
        });
        turn(&app, &mut native);
        let asks = item_asks_for_test(&app.net.network, CHAT, chat);
        let Some((ask, _)) = (asks.iter()).find(|(_, route)| route.as_str() == place) else {
            panic!("a link from {from} did not ask the chat pane: {asks:?}");
        };
        intent_for_test(
            &app.net.network,
            CHAT,
            chat,
            Intent::Item(*ask, "room/1".into()),
        );
        turn(&app, &mut native);
        let chats = desk.read_with(&native, |desk, _| {
            (desk.get().panes.iter())
                .filter(|pane| pane.program() == Some(CHAT))
                .count()
        });
        assert_eq!(chats, 1, "a link from {from} opened another chat pane");
        assert_eq!(
            take_route(&app.net.network, CHAT, chat).as_deref(),
            Some(place),
            "a link from {from} did not reach the pane showing its room"
        );
    }
}

#[gpui_kit::test]
fn each_sidebar_row_opens_its_own_pane_and_raises_it_again(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test, take_route};
    const CHAT: &str = "row-panes";
    let (app, console, _, mut native, _) = floating_console(CHAT, cx);
    let roster = crate::runtime::Roster::listing(&[CHAT]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let sidebar = app.windows.read_with(&native, |windows, _| {
        windows.own(console).expect("the console").sidebar.clone()
    });
    let click = |room: &str, native: &mut VisualTestContext| {
        native.update(|_, cx| {
            sidebar.update(cx, |slot, cx| slot.seat(Some("sidebar"), cx));
            let slotted = sidebar
                .read(cx)
                .hosted()
                .expect("a seated sidebar")
                .instance;
            app.windows.update(cx, |windows, cx| {
                windows.open_link(
                    &windows.home().clone(),
                    &format!("duck://{CHAT}/{room}"),
                    Some(("sidebar", slotted)),
                    cx,
                )
            });
        });
        turn(&app, native);
    };
    let desk = desk_of(&app, console, &native);
    let panes = |native: &VisualTestContext| -> Vec<u64> {
        let layout = desk.read_with(native, |desk, _| desk.get().clone());
        (layout.panes.iter())
            .filter(|pane| pane.program() == Some(CHAT))
            .map(|pane| pane.instance)
            .collect()
    };
    let before = panes(&native);
    let mut opened = Vec::new();
    for room in ["room/all", "room/qa"] {
        click(room, &mut native);
        let new: Vec<u64> = (panes(&native).into_iter())
            .filter(|instance| !before.contains(instance) && !opened.contains(instance))
            .collect();
        let [instance] = new.as_slice() else {
            panic!("{room} opened {new:?}, not one pane of its own");
        };
        assert_eq!(
            take_route(&app.net.network, CHAT, *instance).as_deref(),
            Some(room)
        );
        opened.push(*instance);
    }
    let count = panes(&native).len();
    for (instance, room) in opened.iter().zip(["room/all", "room/qa"]) {
        click(room, &mut native);
        assert_eq!(
            panes(&native).len(),
            count,
            "{room} opened a second pane while its first had not said what it shows"
        );
        let focused = desk.read_with(&native, |desk, _| {
            let layout = desk.get();
            layout.panes[layout.focused()].instance
        });
        assert_eq!(focused, *instance, "{room}'s own pane is not in front");
        assert_eq!(
            take_route(&app.net.network, CHAT, *instance).as_deref(),
            Some(room)
        );
    }
    crate::runtime::seat_for_test(&app.net.network, CHAT, 560);
    turn(&app, &mut native);
    for (instance, room) in opened.iter().zip(["room/all", "room/qa"]) {
        intent_for_test(
            &app.net.network,
            CHAT,
            *instance,
            Intent::Showing(room.into()),
        );
    }
    turn(&app, &mut native);
    let count = panes(&native).len();
    click("room/all", &mut native);
    assert_eq!(
        panes(&native).len(),
        count,
        "the first row opened a second pane"
    );
    let focused = desk.read_with(&native, |desk, _| {
        let layout = desk.get();
        layout.panes[layout.focused()].instance
    });
    assert_eq!(focused, opened[0], "the first row's pane is not in front");
    for _ in 0..2 {
        native.update(|_, cx| {
            sidebar.update(cx, |slot, cx| slot.seat(Some("sidebar"), cx));
            let slotted = sidebar
                .read(cx)
                .hosted()
                .expect("a seated sidebar")
                .instance;
            app.windows.update(cx, |windows, cx| {
                windows.open_link(
                    &windows.home().clone(),
                    &format!("duck://{CHAT}"),
                    Some(("sidebar", slotted)),
                    cx,
                )
            });
        });
        turn(&app, &mut native);
    }
    assert_eq!(
        panes(&native).len(),
        count,
        "a Programs row opened a pane of its own"
    );
}

/// A launch handed a notice row of its chain (its banner clicked in another copy) opens that row
/// as a click on the banner here does.
#[gpui_kit::test]
fn a_launch_handed_a_notice_row_opens_that_row(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    let chain = "home#0b0b0b0b";
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            chain: chain.into(),
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &["chat"], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.notifications.read_with(cx, |notifications, _| {
        let at = crate::runtime::notify::wall();
        notifications.center().lock().post_host(
            Phrase::as_is("Ducktape 0.2.0 is ready."),
            Phrase::as_is("Restart to update."),
            "update",
            at,
        )
    });
    let row = app.notifications.read_with(cx, |notifications, _| {
        notifications
            .rows_where(|entry| entry.tag == "update")
            .into_iter()
            .next()
            .expect("the update's row")
            .id
    });
    let launch = crate::profile::Launch {
        notice: Some(crate::shell::NoticeRow {
            chain: chain.into(),
            row,
        }),
        ..crate::profile::Launch::default()
    };
    app.windows
        .update(cx, |windows, cx| windows.launched(launch, cx));
    cx.run_until_parked();
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(super::SettingsPage::Updates)),
        "the handed row did not open"
    );
}

#[gpui_kit::test]
fn a_new_account_stays_at_what_stood_open_as_it_was_made(cx: &mut TestAppContext) {
    const PROGRAM: &str = "somebody/rooms";
    const SIDEBAR: &str = "welcome-test-sidebar";
    let (app, key) = console(cx);
    app.session.update(cx, |session, cx| {
        let mut state = SessionState::booted(&ducktape_host::session::KnownState::load());
        state.chain = "testkit#0a1b2c3d".into();
        session.seed(state, cx);
    });
    let roles = abi::Roles::from_iter([(crate::runtime::slot::ROLE, SIDEBAR)]);
    app.net.network.roster().bind(Some(roles));
    crate::runtime::seat_starting_for_test(&app.net.network, SIDEBAR, "@somebody/rooms");
    listed(&app, &[PROGRAM, SIDEBAR], cx);
    app.account.update(cx, |account, cx| account.welcome(cx));
    cx.run_until_parked();
    assert_eq!(programs(&app, key, cx), ["chat"]);
}

/// The desk first opens over its display's work area, in place rather
/// than a full-screen space: crossing from the launcher, and opened as
/// the desk.
#[gpui_kit::test]
fn the_first_desk_fills_its_display(cx: &mut TestAppContext) {
    use crate::shell::layers::LAUNCHER_SIZE;
    let opened_on = |screen: super::Screen, cx: &mut TestAppContext| {
        let app = cx.update(|cx| {
            gpui_kit::init(cx);
            let app = super::tests::entities(cx);
            Windows::forget_closed(&app.windows, cx);
            app
        });
        app.screen.update(cx, |it, cx| it.set(screen, cx));
        cx.run_until_parked();
        let key = app.windows.update(cx, |windows, cx| {
            windows.open(WindowKind::Console, None, None, cx)
        });
        cx.run_until_parked();
        let handle = app
            .windows
            .read_with(cx, |windows, _| windows.handles()[&key]);
        (app, handle)
    };
    let frame = |handle: gpui_kit::AnyWindowHandle, cx: &mut TestAppContext| {
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    let display = window.display(cx).expect("a display");
                    let work = display.visible_bounds().size;
                    (window.bounds().size, work, window.is_fullscreen())
                })
                .expect("the console")
        })
    };
    let (app, handle) = opened_on(super::Screen::Connect, cx);
    let launcher = size(px(LAUNCHER_SIZE.0), px(LAUNCHER_SIZE.1));
    assert_eq!(frame(handle, cx).0, launcher, "the launcher at its size");
    app.screen
        .update(cx, |it, cx| it.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let (desk, work, full) = frame(handle, cx);
    assert_eq!(desk, work, "crossed from the launcher, it fills");
    assert!(!full, "in place");

    let (_app, handle) = opened_on(super::Screen::Desk, cx);
    let (desk, work, full) = frame(handle, cx);
    assert_eq!(desk, work, "opened as the desk, it fills the work area");
    assert!(!full, "in place");
}

#[gpui_kit::test]
fn a_console_is_sized_for_the_desk_before_the_desk_is_drawn(cx: &mut TestAppContext) {
    use crate::shell::layers::{SIDEBAR, chrome_inset};
    use crate::shell::layouts::DrawnLayout;
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = super::tests::entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let shows = |screen: super::Screen, cx: &mut TestAppContext| {
        app.screen.update(cx, |it, cx| it.set(screen, cx));
    };
    shows(super::Screen::Connect, cx);
    let key = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, None, None, cx)
    });
    cx.run_until_parked();
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
    let work = cx.update(|cx| {
        let work = handle.update(cx, |_, window, cx| {
            window.display(cx).expect("a display").visible_bounds().size
        });
        work.expect("the console")
    });
    shows(super::Screen::Desk, cx);
    assert_eq!(size_of(&app, key, cx), work, "the desk was drawn first");
    cx.simulate_window_resize(handle, work);
    let desk = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().desk);
    let (wide, tall) = desk.expect("the desk hears its room with the size it comes from");
    let beside = (f32::from(work.width) - wide, f32::from(work.height) - tall);
    let chrome = [DrawnLayout::Bar, DrawnLayout::Sidebar].map(|layout| {
        let inset = chrome_inset(layout, SIDEBAR);
        (inset.left, inset.top)
    });
    assert!(chrome.contains(&beside), "{beside:?} is no chrome's");
}

#[gpui_kit::test]
fn a_pane_on_its_way_to_a_window_of_its_own_is_seen_until_that_stands(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&console]);
    let keeps_its_picture = |cx: &mut TestAppContext| {
        cx.update(|cx| handle.update(cx, |_, window, _| window.holds_its_picture()))
            .expect("the console")
    };
    let goes = |cx: &mut TestAppContext| {
        let gone = (app.windows).update(cx, |windows, cx| {
            windows.pop_out(console, 0, None, None, cx)
        });
        gone.expect("a view goes to a window of its own")
    };
    goes(cx);
    assert!(keeps_its_picture(cx), "the pane is seen in neither window");
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 2);
    assert!(!keeps_its_picture(cx), "the console stands still for good");
    desk_of(&app, console, cx).update(cx, |desk, cx| desk.another("files", cx));
    cx.run_until_parked();
    let refused = goes(cx);
    assert!(keeps_its_picture(cx));
    app.windows.update(cx, |windows, cx| {
        windows.did_not_open(refused, &app.session, &"no display", cx)
    });
    assert!(!keeps_its_picture(cx), "nothing it waits for will come");
}

#[gpui_kit::test]
fn a_desk_hears_its_room_as_its_window_ends_keeping_its_picture(cx: &mut TestAppContext) {
    use crate::shell::layers::SIDEBAR;
    use crate::shell::layers::tests::draw_as;
    use crate::shell::layouts::DrawnLayout;
    let (app, console) = console(cx);
    draw_as(&app, DrawnLayout::Sidebar, cx);
    the_platform_reports_the_size_it_gave(&app, console, cx);
    let room = |cx: &mut TestAppContext| {
        let desk = desk_of(&app, console, cx);
        let room = desk.read_with(cx, |desk, _| desk.get().desk);
        room.expect("the desk heard its room")
    };
    let (wide, tall) = room(cx);
    let gone = (app.windows).update(cx, |windows, cx| {
        windows.pop_out(console, 0, None, None, cx)
    });
    gone.expect("a view goes to a window of its own");
    (app.prefs).update(cx, |prefs, cx| prefs.drag_sidebar_width(SIDEBAR + 80., cx));
    assert_eq!(room(cx), (wide, tall), "nothing of it is drawn yet");
    cx.run_until_parked();
    assert_eq!(room(cx), (wide - 80., tall));
}

/// A console whose network came, or came and went, while the platform made
/// it stands as its network ended, and the desk still fills its display.
#[gpui_kit::test]
fn a_console_that_crossed_while_it_opened_stands_as_it_ended(cx: &mut TestAppContext) {
    use super::Screen::{Connect, Desk};
    use crate::shell::layers::LAUNCHER_SIZE;
    for back in [false, true] {
        let app = cx.update(|cx| {
            gpui_kit::init(cx);
            let app = super::tests::entities(cx);
            Windows::forget_closed(&app.windows, cx);
            app
        });
        let cross = |to: super::Screen, cx: &mut TestAppContext| {
            app.screen.update(cx, |it, cx| it.set(to, cx));
        };
        cross(Connect, cx);
        cx.run_until_parked();
        let key = app.windows.update(cx, |windows, cx| {
            windows.open(WindowKind::Console, None, None, cx)
        });
        let handle = |cx: &mut TestAppContext| {
            app.windows
                .read_with(cx, |windows, _| windows.handles().get(&key).copied())
        };
        let sizes = |cx: &mut TestAppContext| {
            let handle = handle(cx).expect("the console");
            cx.update(|cx| {
                handle
                    .update(cx, |_, window, cx| {
                        let display = window.display(cx).expect("a display");
                        (window.bounds().size, display.visible_bounds().size)
                    })
                    .expect("the console")
            })
        };
        cross(Desk, cx);
        if back {
            cross(Connect, cx);
        }
        assert!(handle(cx).is_none(), "it crossed before it opened");
        cx.run_until_parked();
        if back {
            let launcher = size(px(LAUNCHER_SIZE.0), px(LAUNCHER_SIZE.1));
            assert_eq!(sizes(cx).0, launcher);
            cross(Desk, cx);
            cx.run_until_parked();
        }
        let (desk, work) = sizes(cx);
        assert_eq!(desk, work, "came and went: {back}");
    }
}

#[gpui_kit::test]
fn a_programs_root_opens_beside_its_open_item_rather_than_jumping_to_it(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    let (app, key) = console(cx);
    let seats = app.windows.read_with(cx, |windows, _| {
        windows.own(key).expect("its window").net.seats.clone()
    });
    let desk = desk_of(&app, key, cx);
    let pick = |program: &'static str, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.select_view(program, &windows.home().clone(), cx)
        });
        cx.run_until_parked();
    };
    for program in ["chat", "pages"] {
        pick(program, cx);
        let shown = desk.read_with(cx, |desk, _| {
            let layout = desk.get();
            layout.panes[layout.focused()].instance
        });
        let item = format!("{program}-item");
        seats.update(cx, |_, cx| {
            cx.emit(SeatsEvent::Showing(shown, item.clone()));
            cx.emit(SeatsEvent::Turned(shown));
        });
        cx.run_until_parked();
        pick(program, cx);
        let layout = desk.read_with(cx, |desk, _| desk.get().clone());
        let front = &layout.panes[layout.focused()];
        assert_eq!(front.program(), Some(program));
        assert_ne!(
            front.instance, shown,
            "{program}'s root is in front, not its open item"
        );
        assert_eq!(front.item, None);
        let item_stays = (layout.panes.iter())
            .any(|pane| (pane.instance == shown) & (pane.item.as_deref() == Some(item.as_str())));
        assert!(item_stays, "{program}'s open item stays open");
        pick(program, cx);
        let again = desk.read_with(cx, |desk, _| desk.get().clone());
        assert_eq!(
            (again.panes.len(), again.panes[again.focused()].instance),
            (layout.panes.len(), front.instance),
            "{program}'s root shown already comes forward, not opened twice"
        );
    }
}

#[gpui_kit::test]
fn settings_opens_in_a_window_of_its_own_over_a_launcher_screen_the_desk_opened(
    cx: &mut TestAppContext,
) {
    let (app, key) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Founding, cx));
    cx.run_until_parked();
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    let shown = app.windows.read_with(cx, |windows, cx| {
        let console = *windows.own(key)?.overlays.read(cx).get();
        let settings =
            settings_window(windows).and_then(|at| *windows.settings_over(at)?.read(cx).get());
        Some((console, settings))
    });
    assert_eq!(
        shown,
        Some((None, Some(Overlay::Settings(Default::default())))),
        "Settings was drawn over the founding screen, not in a window of its own"
    );
}

const SETTINGS_ON_NOTIFICATIONS: &str = "ducktape:settings/notifications";

fn settings_opened_on(host: TestHost, cx: &mut TestAppContext) -> (Entities, WindowKey) {
    host_for_test(host);
    let (app, console) = console(cx);
    app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(super::SettingsPage::Notifications), cx)
    });
    cx.run_until_parked();
    (app, console)
}

fn ready(app: &Entities, cx: &mut TestAppContext) {
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(app, &["chat"], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
}

#[gpui_kit::test]
fn a_web_page_shows_settings_on_the_console_and_reuses_it_for_an_address(cx: &mut TestAppContext) {
    let host = TestHost::OverCurrent;
    let (app, console) = settings_opened_on(host, cx);
    assert_eq!(
        windows_asked_for_test(),
        [(host, SETTINGS_ON_NOTIFICATIONS.to_owned())]
    );
    assert_eq!(window_count(&app, cx), 1, "the app keeps only its console");
    let current = app.windows.read_with(cx, |windows, _| {
        assert_eq!(settings_window(windows), None);
        windows.own(console).unwrap().overlays.clone()
    });
    assert_eq!(
        current.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Settings(super::SettingsPage::Notifications))
    );
    ready(&app, cx);
    app.windows.update(cx, |windows, cx| {
        windows.hold_links(vec!["ducktape:settings/appearance".to_owned()], cx)
    });
    cx.run_until_parked();
    assert_eq!(
        current.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Settings(super::SettingsPage::Appearance))
    );
    assert_eq!(window_count(&app, cx), 1);
}

#[gpui_kit::test]
fn memory_asked_for_in_settings_over_the_desk_is_seen_there(cx: &mut TestAppContext) {
    let (app, console) = settings_opened_on(TestHost::OverCurrent, cx);
    ready(&app, cx);
    app.windows
        .update(cx, |windows, cx| windows.open_memory(cx));
    cx.run_until_parked();
    let desk = desk_of(&app, console, cx);
    assert!(desk.read_with(cx, |desk, _| desk.holds(Content::Memory)));
    let lies_over = app.windows.read_with(cx, |windows, cx| {
        *windows.own(console).unwrap().overlays.read(cx).get()
    });
    assert_eq!(lies_over, None);
    assert_eq!(window_count(&app, cx), 1);
}

fn separate(app: &Entities, cx: &mut TestAppContext) {
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn switching_to_separate_windows_keeps_the_settings_surface_until_closed(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    ready(&app, cx);
    desk_of(&app, console, cx).update(cx, |desk, cx| drop(desk.close(0, cx)));
    host_for_test(TestHost::OverCurrent);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    separate(&app, cx);
    let overlays = app.windows.read_with(cx, |windows, _| {
        assert_eq!(windows.console(), Some(console));
        windows.own(console).unwrap().overlays.clone()
    });
    let settings = Overlay::Settings(super::SettingsPage::Appearance);
    assert_eq!(overlays.read_with(cx, |it, _| *it.get()), Some(settings));
    overlays.update(cx, |it, cx| it.close(settings, cx));
    cx.run_until_parked();
    let left = app.windows.read_with(cx, |windows, _| windows.console());
    assert_eq!(left, Some(console), "the control center went with Settings");
}

#[gpui_kit::test]
fn settings_draws_on_a_program_and_a_bell_without_a_console(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    cx.update(ducktape_host::ax::natives::serve);
    ready(&app, cx);
    separate(&app, cx);
    let program = popped(&app, console, cx);
    cx.update(|cx| super::windows::close(&app.windows, console, cx));
    cx.run_until_parked();
    host_for_test(TestHost::OverCurrent);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    let (overlays, handle) = app.windows.read_with(cx, |windows, _| {
        assert_eq!(windows.console(), None);
        let own = windows.own(program).unwrap();
        (own.overlays.clone(), windows.handles()[&program])
    });
    cx.update_window(handle, |_, window, cx| {
        ducktape_host::render::draw_frame(window, cx);
        window.simulate_next_frame(cx);
        ducktape_host::render::draw_frame(window, cx);
        crate::shell::layers::tests::native(None, "settings-close", window, cx);
    })
    .unwrap();
    let settings = Overlay::Settings(super::SettingsPage::Appearance);
    assert_eq!(overlays.read_with(cx, |it, _| *it.get()), Some(settings));
    overlays.update(cx, |it, cx| it.close(settings, cx));
    host_for_test(TestHost::Desktop);
    app.windows
        .update(cx, |windows, cx| windows.show_notifications(cx));
    cx.run_until_parked();
    let bell = app.windows.read_with(cx, |windows, _| {
        let control_center = windows.console().expect("it came back for the bell");
        windows.own(control_center).unwrap().overlays.clone()
    });
    host_for_test(TestHost::OverCurrent);
    let notifications = Overlay::Settings(super::SettingsPage::Notifications);
    bell.update(cx, |it, cx| it.open(notifications, cx));
    cx.run_until_parked();
    assert_eq!(bell.read_with(cx, |it, _| *it.get()), Some(notifications));
    assert_eq!(window_count(&app, cx), 2);
}

#[gpui_kit::test]
fn a_popout_handled_by_the_host_leaves_only_the_console(cx: &mut TestAppContext) {
    host_for_test(TestHost::Web);
    let (app, _) = console(cx);
    app.windows.update(cx, |windows, cx| {
        windows.open_another(Content::Help, &app.net, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        windows_asked_for_test(),
        [(TestHost::Web, "ducktape:help".to_owned())]
    );
    assert_eq!(window_count(&app, cx), 1);
}

#[gpui_kit::test]
fn a_desktop_opens_settings_in_an_os_window_of_the_apps_own(cx: &mut TestAppContext) {
    let (app, _) = settings_opened_on(TestHost::Desktop, cx);
    let asked = [(TestHost::Desktop, SETTINGS_ON_NOTIFICATIONS.to_owned())];
    assert_eq!(windows_asked_for_test(), asked);
    assert_eq!(window_count(&app, cx), 2);
    let settings = app
        .windows
        .read_with(cx, |windows, _| settings_window(windows));
    assert!(settings.is_some(), "Settings is a window of the app's own");
}

#[gpui_kit::test]
fn a_launch_on_a_settings_address_opens_settings_on_its_page_again(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    ready(&app, cx);
    let launch = vec![SETTINGS_ON_NOTIFICATIONS.to_owned()];
    app.windows
        .update(cx, |windows, cx| windows.hold_links(launch, cx));
    cx.run_until_parked();
    let settings = app.windows.read_with(cx, |windows, _| {
        let at = settings_window(windows).expect("a Settings window");
        windows.settings_over(at).unwrap().clone()
    });
    let shown = settings.read_with(cx, |it, _| *it.get());
    let notifications = super::SettingsPage::Notifications;
    assert_eq!(shown, Some(Overlay::Settings(notifications)));
}

#[gpui_kit::test]
fn a_link_a_view_asks_for_never_opens_one_of_the_apps_own_windows(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    ready(&app, cx);
    for address in [
        SETTINGS_ON_NOTIFICATIONS,
        "ducktape:add-device",
        "ducktape:account",
    ] {
        app.windows.update(cx, |windows, cx| {
            windows.open_link(&windows.home().clone(), address, Some(("chat", 1)), cx)
        });
        cx.run_until_parked();
    }
    assert_eq!(
        window_count(&app, cx),
        1,
        "nothing opened beside the console"
    );
    let open = app.windows.read_with(cx, |windows, cx| {
        *windows.own(console).unwrap().overlays.read(cx).get()
    });
    assert_eq!(open, None, "no dialog opened over the console");
}
