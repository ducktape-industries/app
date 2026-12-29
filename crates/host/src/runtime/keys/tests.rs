use super::*;

fn call(changes: bool) -> Call {
    match changes {
        true => Call::Found {
            place: "dm-1-2".into(),
        },
        false => Call::SignatureKey {},
    }
}

fn disk(chain: &str) -> Disk {
    Disk {
        file: store::scratch_file("chat"),
        chain: chain.into(),
        signer: "aa".into(),
        device: Vec::new(),
        program: "chat",
        account: 1,
        was: Vec::new(),
    }
}

#[test]
fn asks_read_as_their_requests() {
    let asked = methods::KeysAsk {
        program: "chat".into(),
        call: vec![1, 2],
    };
    assert_eq!(
        Ask::read(Capability::Key, "mls", &wire::encode(&asked)),
        Some(Ok(Ask::Call("chat".into(), vec![1, 2])))
    );
    assert_eq!(
        Ask::read(
            Capability::Key,
            "mls_turn",
            &wire::encode(&"chat".to_owned())
        ),
        Some(Ok(Ask::Turn("chat".into())))
    );
    assert_eq!(Ask::read(Capability::Key, "sign", &[]), None);
    let malformed = Ask::read(Capability::Key, "mls", &[9])
        .unwrap()
        .unwrap_err();
    assert_eq!(malformed.code, refusal::MALFORMED_REQUEST);
}

#[test]
fn a_change_is_made_only_in_the_askers_own_turn() {
    let refused = |holder, asker| admitted(holder, asker, &call(true)).unwrap_err().code;
    assert_eq!(refused(None, 7), "wrong_state", "no turn is held");
    assert_eq!(refused(Some(8), 7), "wrong_state", "another view holds it");
    assert!(admitted(Some(7), 7, &call(true)).is_ok());
    assert!(
        admitted(None, 7, &call(false)).is_ok(),
        "a read needs no turn"
    );
}

#[test]
fn a_view_reaches_its_own_programs_member_alone() {
    let view = crate::runtime::kernel::tests::view();
    assert_eq!(its_own(&view, view.program), Some(view.program));
    assert_eq!(its_own(&view, "chat"), None);
    assert_eq!(its_own(&view, "files"), None);
    let refused = located(&view, &None, "files").unwrap_err();
    assert_eq!(refused.code, "unauthorized");
}

#[test]
fn a_view_reaches_its_programs_member_by_the_id_its_code_was_written_as() {
    let view = crate::runtime::kernel::tests::view_written_as("acme/talk");
    assert_eq!(its_own(&view, "acme/talk"), Some(view.program));
    assert_eq!(its_own(&view, view.program), Some(view.program));
    assert_eq!(its_own(&view, "acme/mail"), None);
}

#[test]
fn an_ended_turn_frees_its_holder() {
    let member = Member::default();
    member.seat.blocking_lock().holder = Some(7);
    let disk = disk("dev#01");
    futures::executor::block_on(left(&member, &disk));
    assert_eq!(member.seat.blocking_lock().holder, None);
}

#[test]
fn a_value_taken_out_of_the_members_store_is_gone() {
    let disk = disk("dev#01");
    let kept = |name| futures::executor::block_on(disk.kept(name)).unwrap();
    for name in ["mls/a", "mls/b"] {
        futures::executor::block_on(disk.keep(name, vec![1, 2])).unwrap();
    }
    futures::executor::block_on(disk.remove("mls/a")).unwrap();
    assert_eq!(kept("mls/a"), None);
    assert_eq!(kept("mls/b"), Some(vec![1, 2]));
}

#[test]
fn what_a_member_lends_is_the_devices_once_it_is_answered_and_a_refusal_is_said() {
    let locked = disk(contract::testing::LENDS_NOTHING);
    let disk = disk("lent#01");
    futures::executor::block_on(async {
        disk.lend(vec![7], Some(vec![1])).await.unwrap();
        disk.lend(vec![7], None).await.unwrap();
        disk.lend_keys(Some(vec![2])).await.unwrap();
        disk.lend_keys(None).await.unwrap();
        let refused = locked.lend(vec![7], None).await.unwrap_err();
        assert_eq!(refused.code, refusal::HOST_FAULT);
    });
    let keys = mls_keys::keys_of(disk.program);
    let lent = |group: &[u8], reader| Lent {
        chain: "lent#01".into(),
        account: 1,
        group: group.to_vec(),
        reader,
    };
    let of_the_group = [lent(&[7], Some(vec![1])), lent(&[7], None)];
    let of_the_program = [lent(&keys, Some(vec![2])), lent(&keys, None)];
    let told = contract::testing::lent_for_test("lent#01");
    assert_eq!(told, [of_the_group, of_the_program].concat());
}
