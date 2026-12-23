use super::*;

fn call(changes: bool) -> Call {
    match changes {
        true => Call::Found {
            place: "dm-1-2".into(),
        },
        false => Call::SignatureKey {},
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
fn an_ended_turn_frees_its_holder() {
    let member = Member::default();
    member.seat.blocking_lock().holder = Some(7);
    let disk = Disk {
        file: store::scratch_file("chat"),
        chain: "dev#01".into(),
        signer: "aa".into(),
        device: Vec::new(),
        program: "chat",
        account: 1,
        was: Vec::new(),
    };
    futures::executor::block_on(left(&member, &disk));
    assert_eq!(member.seat.blocking_lock().holder, None);
}

#[test]
fn a_value_taken_out_of_the_members_store_is_gone() {
    let disk = Disk {
        file: store::scratch_file("chat"),
        chain: "dev#01".into(),
        signer: "aa".into(),
        device: Vec::new(),
        program: "chat",
        account: 1,
        was: Vec::new(),
    };
    let kept = |name| futures::executor::block_on(disk.kept(name)).unwrap();
    for name in ["mls/a", "mls/b"] {
        futures::executor::block_on(disk.keep(name, vec![1, 2])).unwrap();
    }
    futures::executor::block_on(disk.remove("mls/a")).unwrap();
    assert_eq!(kept("mls/a"), None);
    assert_eq!(kept("mls/b"), Some(vec![1, 2]));
}
