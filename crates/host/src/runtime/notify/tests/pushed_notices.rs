use super::*;
use crate::runtime::notify::center::About;

const ASK: &str = "approval/7";

fn file(center: &mut Center, change: u64, title: &str) -> (Delivery, Option<Notice>) {
    let about = About {
        item: "approval/7".into(),
        title: "Rent".into(),
        change: Some(change),
        at: Some(90),
        ..About::default()
    };
    let allowed = settings(Some(Permission::Allow));
    let ask = Notification {
        attention: true,
        ..post(title, ASK)
    };
    center.post_about(CHAIN, &allowed, "chat", "Sidebar", ask, about, 100)
}

fn hand_back(center: &mut Center, notice: &Notice, opened: bool) -> bool {
    center.carried(&settings(Some(Permission::Allow)), notice, 130, opened)
}

#[test]
fn a_filed_notice_the_os_hands_back_is_its_own_row_and_a_tap_reads_it() {
    let mut center = Center::default();
    let (_, banner) = file(&mut center, 7, "ada asks");
    let banner = banner.expect("bannered");
    let push = pushed(7, "in the words of its push", ASK, "");
    for tapped in [&banner, &push] {
        let mut center = Center::default();
        file(&mut center, 7, "ada asks");
        for notice in [&banner, &push] {
            assert!(!hand_back(&mut center, notice, false));
        }
        assert_eq!(rows(&center), [("ada asks".into(), 1, false, 90)]);
        assert!(hand_back(&mut center, tapped, true));
        assert_eq!(rows(&center), [("ada asks".into(), 1, true, 90)]);
        assert_eq!(center.unread(CHAIN), 0);

        let (posted, _) = file(&mut center, 8, "ada asks");
        assert_eq!(posted, Delivery::Banner, "a later one in the same words");
        assert_eq!(rows(&center), [("ada asks".into(), 2, false, 90)]);
    }
}

#[test]
fn a_push_of_a_later_notice_stands_in_the_row_of_the_same_thing() {
    let mut center = Center::default();
    file(&mut center, 7, "ada asks");
    let later = pushed(9, "ada asks again", ASK, "");
    assert!(hand_back(&mut center, &later, false));
    let again = [("ada asks again".into(), 2, false, 130)];
    assert_eq!(rows(&center), again);
    assert_eq!(center.unread_items(CHAIN)[0].item, "approval/7");
    let row = center.entries(CHAIN).next().expect("the row of both");
    assert!(row.waiting, "a push does not say that it waits no more");
    let earlier = pushed(7, "ada asks", ASK, "");
    assert!(!hand_back(&mut center, &earlier, false));

    let logged = (Delivery::Logged, None);
    assert_eq!(file(&mut center, 8, "between them"), logged);
    assert_eq!(rows(&center), again);
    assert_eq!(file(&mut center, 9, "ada asks again"), logged);
    assert_eq!(
        rows(&center),
        [("ada asks again".into(), 2, false, 90)],
        "it is of the time it was made once it is filed"
    );
}

#[test]
fn a_pushed_notice_taken_back_before_it_was_filed_is_read() {
    let mut center = Center::default();
    assert!(hand_back(
        &mut center,
        &pushed(7, "ada asks", ASK, ""),
        false
    ));
    let read = (vec!["chat".to_owned()], true);
    assert_eq!(center.read_change(CHAIN, ASK), read);
    assert_eq!(center.unread(CHAIN), 0);
}
