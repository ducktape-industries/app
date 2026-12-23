use super::*;
use crate::locale::Tongue;
use crate::session::Shared;
use gpui_kit::TestAppContext;

fn rows(center: &CenterHandle) -> Vec<(String, String)> {
    let center = center.lock();
    let rows = center.entries("");
    rows.map(|row| (row.tag.clone(), row.body.clone()))
        .collect()
}

fn shared(cx: &mut TestAppContext) -> (Shared, CenterHandle) {
    let center = CenterHandle::default();
    let shared = cx.update(|cx| Shared::for_test(Default::default(), center.clone(), cx));
    (shared, center)
}

#[gpui_kit::test]
fn a_device_that_does_not_keep_a_file_says_so_once_until_it_keeps_every_one(
    cx: &mut TestAppContext,
) {
    let (shared, center) = shared(cx);
    let (device, unkept) = watch::channel(Unkept::new());
    let toast = shared.toast.clone();
    cx.update(|cx| follow_unkept(unkept, center.clone(), toast, cx));
    cx.run_until_parked();
    assert!(rows(&center).is_empty(), "told of nothing");
    let refuse = |what: &str| {
        let why = Why::Said(noded_client::words::own("the disk is slow"));
        device.send_modify(|unkept| drop(unkept.insert(what.into(), why)))
    };
    refuse("prefs.json");
    cx.run_until_parked();
    let told = rows(&center);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, UNKEPT);
    assert!(told[0].1.contains("the disk is slow"), "{told:?}");
    let standing =
        |cx: &TestAppContext| (shared.toast).read_with(cx, |toast, _| toast.standing().clone());
    assert_eq!(standing(cx), not_kept(&Why::Full)[0]);
    let unread = shared.notifications.read_with(cx, |rows, _| rows.unread());
    assert_eq!(unread, 1, "the bell did not hear it");

    refuse("notices.log");
    device.send_modify(|unkept| drop(unkept.remove(std::path::Path::new("prefs.json"))));
    cx.run_until_parked();
    assert_eq!(rows(&center).len(), 1, "one row while a file is unkept");
    assert!(!standing(cx).is_empty(), "a file is unkept still");
    device.send_modify(Unkept::clear);
    cx.run_until_parked();
    assert!(rows(&center).is_empty(), "said after every file was kept");
    assert!(
        standing(cx).is_empty(),
        "it stands after every file was kept"
    );

    refuse("prefs.json");
    cx.run_until_parked();
    let other = phrase(
        "That link opens nothing here.",
        "이 링크로 열 것이 없습니다.",
    );
    (shared.toast).update(cx, |toast, cx| toast.failed(other.clone(), cx));
    device.send_modify(Unkept::clear);
    cx.run_until_parked();
    assert_eq!(standing(cx), other, "another failure went with it");
}

#[test]
fn a_full_device_is_said_in_the_apps_words() {
    let [_, said] = not_kept(&Why::Full);
    let said = said.of(Tongue::Korean);
    assert!(
        said.ends_with("Ducktape가 쓸 저장 공간이 남아 있지 않습니다."),
        "{said}"
    );
}

#[gpui_kit::test]
fn an_only_key_that_may_be_cleared_is_told_until_the_account_has_another(cx: &mut TestAppContext) {
    let (shared, center) = shared(cx);
    let hears = |may_go: bool, cx: &mut TestAppContext| {
        (shared.account).update(cx, |_, cx| cx.emit(AccountEvent::OnlyKeyMayGo(may_go)));
        cx.run_until_parked();
        rows(&center).len()
    };
    assert_eq!(hears(true, cx), 1);
    assert_eq!(hears(true, cx), 1, "said twice");
    assert_eq!(hears(false, cx), 0);
}
