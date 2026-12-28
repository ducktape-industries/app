use super::*;
use crate::locale::Tongue;
use crate::session::Shared;
use gpui_kit::TestAppContext;

fn rows(center: &CenterHandle) -> Vec<(String, String)> {
    rows_on("", center)
}

fn rows_on(chain: &str, center: &CenterHandle) -> Vec<(String, String)> {
    let center = center.lock();
    let rows = center.entries(chain);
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

fn arrived(node: Option<&str>) -> Arrived {
    Arrived {
        network: "pond".to_owned(),
        node: node.map(Into::into),
    }
}

#[gpui_kit::test]
fn a_founders_notice_stands_alone_whatever_a_browser_says_of_its_storage(cx: &mut TestAppContext) {
    let (shared, center) = shared(cx);
    let hears = |may_go: bool, cx: &mut TestAppContext| {
        (shared.account).update(cx, |_, cx| cx.emit(AccountEvent::OnlyKeyMayGo(may_go)));
        cx.run_until_parked();
        let told = rows(&center).into_iter().map(|(tag, _)| tag);
        told.collect::<Vec<String>>()
    };
    assert_eq!(hears(true, cx), [only_key("")]);
    let founding = &shared.net.founding;
    founding.update(cx, |_, cx| cx.emit(arrived(None)));
    cx.run_until_parked();
    for may_go in [true, false, true] {
        assert_eq!(hears(may_go, cx), [founder_key("")], "may go: {may_go}");
    }
}

#[gpui_kit::test]
fn a_founders_only_key_is_told_by_where_the_node_runs_until_another_key_is_made(
    cx: &mut TestAppContext,
) {
    for (node, said) in [
        (None, only_here("pond")),
        (Some("/nodes/pond"), only_this_computer("pond")),
    ] {
        let (shared, center) = shared(cx);
        let founding = &shared.net.founding;
        for _ in 0..2 {
            founding.update(cx, |_, cx| cx.emit(arrived(node)));
            cx.run_until_parked();
            let body = said[1].of(Tongue::English).to_string();
            assert_eq!(rows(&center), [(founder_key(""), body)]);
        }
        let quiet = (shared.toast).read_with(cx, |toast, _| {
            toast.standing().is_empty() & toast.passing().is_empty()
        });
        assert!(quiet, "said over the desk as it opens");
        (shared.account).update(cx, |_, cx| cx.emit(AccountEvent::OnlyKeyMayGo(false)));
        cx.run_until_parked();
        let stands = rows(&center).len();
        assert_eq!(stands, 1, "a device that keeps its keys is no second key");
        (shared.account).update(cx, |account, cx| {
            account.recovery_key_added(&Default::default(), Ok(()), cx)
        });
        cx.run_until_parked();
        assert!(rows(&center).is_empty(), "told after it was done");
    }
}

#[gpui_kit::test]
async fn a_nodes_key_is_settled_by_its_own_copy_alone_which_this_person_alone_reads(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let (shared, center) = shared(cx);
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("identity.key");
    std::fs::write(&key, "05".repeat(32)).unwrap();
    post(&center, &node_key("pond", &key), worth_a_copy("pond"));
    let nodes = &shared.common.local_nodes;
    let stand = || rows_on("pond#0b0b0b0b", &center).len();
    nodes.update(cx, |_, cx| {
        cx.emit(KeySettled(key.with_file_name("other.key")))
    });
    cx.run_until_parked();
    assert_eq!(stand(), 1, "another node's key");
    let copy = dir.path().join("copy.key");
    let to = [
        None,
        Some(dir.path().join("gone/copy.key")),
        Some(copy.clone()),
    ];
    let mut saves = Vec::new();
    for to in to {
        let copying = nodes.update(cx, |nodes, cx| nodes.copy_key("pond", key.clone(), cx));
        cx.simulate_new_path_selection(|_| to);
        let saved = copying.await.map_err(|_| "refused");
        cx.run_until_parked();
        saves.push((saved, stand()));
    }
    assert_eq!(
        saves,
        [(Ok(false), 1), (Err("refused"), 1), (Ok(true), 0)],
        "cancelled, refused and saved"
    );
    assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&key).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
