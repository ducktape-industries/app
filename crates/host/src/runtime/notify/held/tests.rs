//! What a view that lists the held notices is told of them, and what its presses do with them.
use super::*;
use crate::runtime::kernel::in_order;
use crate::runtime::kernel::tests::view;
use crate::runtime::notify::center::Center;
use crate::runtime::notify::settings::{Permission, Settings};
use crate::runtime::view::Press;
use view_wire::methods::{
    LinkPlace, NoticeMenuPart, Notification, NotifyClear, NotifyOpen, NotifyRead, OpenHeld, SlotRow,
};

const CHAIN: &str = "";

fn silent() -> Settings {
    let words = [("chat".to_owned(), Permission::Silent)].into();
    Settings {
        banners: true,
        in_front: false,
        views: [(CHAIN.to_owned(), words)].into(),
        other_network: Default::default(),
        unasked: None,
    }
}

fn post(center: &mut Center, chain: &str, tag: &str, at: i64) -> u64 {
    let notice = Notification {
        title: format!("#{tag}"),
        body: "Ready?".into(),
        tag: tag.into(),
        link: format!("duck://chat/{tag}"),
        ..Default::default()
    };
    center.post(chain, &silent(), "chat", "Chat", notice, at);
    let mut newest = center.entries(chain).filter(|entry| entry.tag == tag);
    newest.next().expect("the row").id
}

fn held(center: &Center, chain: &str) -> Vec<Arc<Entry>> {
    center.entries(chain).cloned().collect()
}

fn ids(said: &HeldNotices) -> Vec<u64> {
    said.put.iter().map(|row| row.id).collect()
}

#[test]
fn a_row_is_said_as_it_comes_changes_and_goes_and_at_no_other_time() {
    let mut center = Center::default();
    let [general, release] = ["general", "release"].map(|tag| post(&mut center, CHAIN, tag, 100));
    let mut both = vec![general, release];
    both.sort_unstable();
    let mut told = Told::default();
    let mut moved = |center: &Center| told.moved_to(held(center, CHAIN), Reading::default(), 160);
    let first = moved(&center);
    let mut said = ids(&first);
    said.sort_unstable();
    assert_eq!((said, first.now), (both, 160));
    let same = moved(&center);
    assert!(same.put.is_empty() && same.gone.is_empty());

    let ops = post(&mut center, CHAIN, "ops", 170);
    assert_eq!(ids(&moved(&center)), [ops], "the new one alone");
    center.read_rows(CHAIN, &[general]);
    let read = moved(&center);
    assert_eq!(ids(&read), [general]);
    assert!(read.put[0].read);
    center.let_go(CHAIN, &[general]);
    let gone = moved(&center);
    assert_eq!((gone.put.len(), gone.gone), (0, vec![general]));
}

#[test]
fn a_row_says_what_its_program_is_called_here_and_is_said_again_as_that_moves() {
    let mut center = Center::default();
    let row = post(&mut center, CHAIN, "general", 100);
    let mut told = Told::default();
    let first = told.moved_to(held(&center, CHAIN), Reading::default(), 160);
    assert_eq!(
        (&*first.put[0].name, &*first.put[0].program),
        ("Chat", "chat")
    );
    assert_eq!(first.put[0].icon, "", "no program of that name is listed");

    let face = SlotFace {
        icon: "icons/messages-square.svg".into(),
        ..Default::default()
    };
    let rail = SlotRail {
        rows: vec![SlotRow {
            program: "chat".into(),
            label: "Rooms".into(),
            face: Some(face),
            ..Default::default()
        }],
    };
    let reading = || Reading::of(Tongue::ENGLISH, &rail);
    let named = told.moved_to(held(&center, CHAIN), reading(), 161);
    assert_eq!(ids(&named), [row]);
    assert_eq!(named.put[0].name, "Rooms");
    assert_eq!(named.put[0].icon, "icons/messages-square.svg");
    let same = told.moved_to(held(&center, CHAIN), reading(), 162);
    assert!(same.put.is_empty());
}

#[test]
fn a_call_is_said_to_ring_until_its_ring_is_over() {
    let ringing = |until| {
        Arc::new(Entry {
            id: 7,
            program: "chat".into(),
            rings: true,
            until,
            at: 100,
            ..Entry::default()
        })
    };
    let (call, mut told) = (ringing(130), Told::default());
    let rings = told.moved_to(vec![call.clone()], Reading::default(), 110);
    assert!(rings.put[0].rings);
    assert_eq!(told.rings_for(110), Some(Duration::from_secs(20)));
    let over = told.moved_to(vec![call], Reading::default(), 130);
    assert!(!over.put[0].rings, "it rings on past its end");
    assert_eq!(told.rings_for(130), None);

    let mut told = Told::default();
    told.moved_to(vec![ringing(0)], Reading::default(), 110);
    assert_eq!(
        told.rings_for(110),
        None,
        "one with no end is not waited for"
    );
}

#[test]
fn what_is_held_is_told_to_the_list_the_shell_seats_and_not_to_the_slots_view() {
    let mut view = view();
    (view.program, view.instance) = ("held-tests-list", 61);
    view.connection.chain = "held-tests-told".into();
    assert!(!tells(&view), "any other view");
    seat_list(view.program, 61);
    assert!(tells(&view));
    unseat_list(view.program, 61);
    assert!(!tells(&view), "its list was closed");
    slot::seat(
        "held-tests-told",
        view.program,
        61,
        slot::Seated::Sidebar(1),
    );
    assert!(!tells(&view), "the sidebar's own view");
    slot::unseat(view.program, 61);
}

fn answered(view: &mut View) -> Result<(), String> {
    match view.pending.pop() {
        Some(wire::Event::Response { result, .. }) => match result {
            Ok(_) => Ok(()),
            Err(refused) => Err(refused.code),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_press_in_the_list_opens_reads_and_lets_go_of_rows_and_nothing_else_does() {
    const HELD: &str = "held-tests-press";
    let mut view = view();
    view.connection.chain = HELD.into();
    let rows = {
        let mut center = center().lock();
        ["general", "release", "ops"].map(|tag| post(&mut center, HELD, tag, 100))
    };
    let unread = || center().lock().unread(HELD);
    let asked = NotifyOpen::encode_request(&OpenHeld {
        id: rows[0],
        place: LinkPlace::Window,
    });
    open(&mut view, 1, &asked);
    assert_eq!(answered(&mut view), Err(refusal::NEEDS_GESTURE.into()));
    assert_eq!((unread(), view.intents.len()), (3, 0), "opened by itself");

    view.activation = Some(Press::now());
    open(&mut view, 2, &asked);
    assert_eq!(answered(&mut view), Ok(()));
    assert_eq!(unread(), 2, "what is opened is read");
    match view.intents.pop() {
        Some(Intent::OpenHeld(entry, place)) => {
            assert_eq!((entry.id, place), (rows[0], LinkPlace::Window));
        }
        other => panic!("{other:?}"),
    }

    view.activation = Some(Press::now());
    let these = NotifyRead::encode_request(&HeldRead::These(vec![rows[1]]));
    read(&mut view, 3, &these);
    assert_eq!(unread(), 1);
    view.activation = Some(Press::now());
    clear(&mut view, 4, &NotifyClear::encode_request(&vec![rows[0]]));
    view.activation = Some(Press::now());
    read(&mut view, 5, &NotifyRead::encode_request(&HeldRead::All));
    let left: Vec<u64> = (held(&center().lock(), HELD).iter())
        .map(|entry| entry.id)
        .collect();
    assert_eq!((left.len(), unread()), (2, 0));
    assert!(!left.contains(&rows[0]));

    view.activation = Some(Press::now());
    view.pending.clear();
    open(&mut view, 6, &asked);
    assert_eq!(answered(&mut view), Err(refusal::MALFORMED_REQUEST.into()));
}

/// Whatever place the list asked for: the keys held at the press say more.
#[test]
fn a_row_pressed_with_the_secondary_key_held_is_read_and_opens_beside_what_is_read() {
    const HELD: &str = "held-tests-aside";
    let mut view = view();
    view.connection.chain = HELD.into();
    let id = post(&mut center().lock(), HELD, "general", 100);
    for place in [LinkPlace::Here, LinkPlace::Window] {
        view.activation = Some(Press::now());
        view.held = crate::runtime::Holding {
            secondary: true,
            ..Default::default()
        };
        let asked = NotifyOpen::encode_request(&OpenHeld { id, place });
        open(&mut view, 1, &asked);
        assert_eq!(answered(&mut view), Ok(()));
        let aside = Intent::OpenAside("duck://chat/general".into());
        assert_eq!(view.intents.pop(), Some(aside));
    }
    assert_eq!(center().lock().unread(HELD), 0);
}

#[test]
fn what_is_read_or_let_go_of_in_the_list_leaves_the_computers_own_list_too() {
    const HELD: &str = "held-tests-banners";
    let mut view = view();
    view.connection.chain = HELD.into();
    let tags = ["general", "release", "ops"];
    let rows = {
        let mut center = center().lock();
        tags.map(|tag| post(&mut center, HELD, tag, 100))
    };
    view.activation = Some(Press::now());
    clear(&mut view, 1, &NotifyClear::encode_request(&vec![rows[0]]));
    view.activation = Some(Press::now());
    read(&mut view, 2, &NotifyRead::encode_request(&HeldRead::All));

    let (done, over) = std::sync::mpsc::channel();
    in_order(&super::super::queue_of("chat"), move || {
        let _ = done.send(());
    });
    over.recv().expect("the banners before it are down");
    let down = crate::contract::testing::banners_withdrawn();
    for tag in tags {
        let banner = (HELD.to_owned(), format!("chat/{tag}"));
        assert!(down.contains(&banner), "{tag} still stands");
    }
}

#[test]
fn the_menu_bar_lists_what_the_notifier_that_hears_the_rows_picked_and_nothing_once_it_ends() {
    const HELD: &str = "held-tests-menu";
    let mut view = view();
    view.connection.chain = HELD.into();
    let menu = NoticeMenu {
        parts: vec![NoticeMenuPart {
            title: "Unread".into(),
            rows: Vec::new(),
        }],
    };
    let asked = methods::SetNotifyMenu::encode_request(&menu);
    let shown = menu_of(HELD);
    pick(&mut view, 1, &asked);
    assert_eq!(*shown.borrow(), NoticeMenu::default(), "nobody hears");

    let first = Picks::on(HELD);
    pick(&mut view, 2, &asked);
    assert_eq!(*shown.borrow(), menu);
    let next = Picks::on(HELD);
    drop(first);
    assert_eq!(*shown.borrow(), menu, "a newer notifier took it over");
    drop(next);
    assert_eq!(*shown.borrow(), NoticeMenu::default());
}
