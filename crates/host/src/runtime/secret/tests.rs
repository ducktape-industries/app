use super::*;
use futures::executor::block_on;

fn seated(signer: &str) -> Option<Vec<u8>> {
    Some(super::super::roster::props(
        true, "dev#01", signer, None, "",
    ))
}

fn connected() -> (View, std::sync::Arc<super::super::roster::Network>) {
    let mut view = crate::runtime::kernel::tests::view();
    let network = super::super::roster::Network::new();
    view.connection = network.connection.lock().unwrap().clone();
    view.connection.chain = "dev#01".into();
    (view, network)
}

fn name(chain: &str, signer: &str, program: &str, key: &str) -> String {
    Owner {
        chain,
        signer,
        program,
    }
    .named(key)
}

fn answers(view: &mut View, enough: usize) -> Vec<(u64, Answer)> {
    let mut changed = view.replies.changes();
    let mut heard = Vec::new();
    block_on(async {
        while heard.len() < enough {
            changed.borrow_and_update();
            view.replies.drain_into(&mut heard);
            if heard.len() < enough {
                changed.changed().await.expect("the key store replied");
            }
        }
    });
    let mut answered: Vec<(u64, Answer)> = heard
        .into_iter()
        .filter_map(|event| match event {
            wire::Event::Response { id, result, .. } => Some((id, result)),
            _ => None,
        })
        .collect();
    answered.sort_by_key(|(id, _)| *id);
    answered
}

#[test]
fn asks_read_as_their_requests_and_a_key_is_never_empty() {
    let key = wire::encode(&"dc/2".to_owned());
    let pair = wire::encode(&("dc/2".to_owned(), Some(b"k".to_vec())));
    assert_eq!(
        Request::read(Capability::Store, "secret_get", &key),
        Some(Ok(Request::Get("dc/2".into())))
    );
    assert_eq!(
        Request::read(Capability::Store, "secret_set", &pair),
        Some(Ok(Request::Set("dc/2".into(), Some(b"k".to_vec()))))
    );
    assert_eq!(Request::read(Capability::Store, "get", &key), None);
    let empty = wire::encode(&String::new());
    let refused = |operation: &str, payload: &[u8]| {
        Request::read(Capability::Store, operation, payload)
            .unwrap()
            .unwrap_err()
            .code
    };
    assert_eq!(refused("secret_get", &empty), refusal::MALFORMED_REQUEST);
    let unnamed = wire::encode(&(String::new(), Some(b"k".to_vec())));
    assert_eq!(refused("secret_set", &unnamed), refusal::MALFORMED_REQUEST);
    assert_eq!(refused("secret_set", &[1]), refusal::MALFORMED_REQUEST);
}

#[test]
fn a_secret_needs_a_seated_key() {
    let (view, _network) = connected();
    for props in [None, seated("")] {
        assert_eq!(
            name_of(&view, &props, "dc/2").unwrap_err().code,
            refusal::SESSION_LOCKED
        );
    }
    assert_eq!(
        name_of(&view, &seated("aa01"), "dc/2").unwrap().0,
        name("dev#01", "aa01", view.program, "dc/2")
    );
}

#[test]
fn a_view_reads_its_secret_on_after_the_device_moved_its_signing_key() {
    let (mut view, _network) = connected();
    let seat = crate::backend::test_seat("dev");
    seat.seat_device_keys(vec!["aa01".into(), "bb02".into()]);
    view.connection.seat = Some(seat);
    let kept = name("dev#01", "aa01", view.program, "seal/device");
    block_on(crate::secrets::keep(&kept, Some(b"device".to_vec()))).unwrap();
    let (named, was) = name_of(&view, &seated("bb02"), "seal/device").unwrap();
    assert_eq!(named, name("dev#01", "bb02", view.program, "seal/device"));
    let request = Request::Get("seal/device".into());
    let read = block_on(super::kept(&named, &was, request)).unwrap();
    assert_eq!(read, wire::encode(&Some(b"device".to_vec())));
    let (_, stranger) = name_of(&view, &seated("cc03"), "seal/device").unwrap();
    assert_eq!(stranger, Vec::<String>::new());
    block_on(crate::secrets::keep(&named, None)).unwrap();
}

#[test]
fn a_store_refusal_reads_as_its_wire_refusal() {
    let no_store = KeyRefusal::NoStore(ducktape_locale::Phrase::as_is(
        "This device has no key store.",
    ));
    assert_eq!(refused(no_store).code, refusal::NO_SECRET_STORE);
    let denied = KeyRefusal::Denied(ducktape_locale::Phrase::as_is("The key store is locked."));
    assert_eq!(refused(denied).code, refusal::SECRET_STORE_REFUSED);
}

#[test]
fn a_secret_is_kept_by_the_key_store_read_back_and_removed() {
    let mut view = crate::runtime::kernel::tests::view();
    let key = "kept-read-removed";
    let named = name("dev#01", "aa01", "telegram", key);
    let set = |value: Option<&[u8]>| Request::Set(key.into(), value.map(<[u8]>::to_vec));
    ask(
        &mut view,
        1,
        named.clone(),
        Vec::new(),
        set(Some(b"auth key")),
    );
    ask(
        &mut view,
        2,
        named.clone(),
        Vec::new(),
        Request::Get(key.into()),
    );
    ask(&mut view, 3, named.clone(), Vec::new(), set(None));
    ask(
        &mut view,
        4,
        named.clone(),
        Vec::new(),
        Request::Get(key.into()),
    );
    let done = wire::encode(&());
    assert_eq!(
        answers(&mut view, 4),
        [
            (1, Ok(done.clone())),
            (2, Ok(wire::encode(&Some(b"auth key".to_vec())))),
            (3, Ok(done)),
            (4, Ok(wire::encode(&None::<Vec<u8>>))),
        ]
    );
    assert!(!crate::contract::testing::secrets_kept().contains_key(&named));
}

#[test]
fn a_key_store_that_says_no_is_told_to_the_view() {
    crate::contract::testing::refuse_secrets(
        "says-no",
        KeyRefusal::Denied(ducktape_locale::Phrase::as_is("The key store is locked.")),
    );
    let mut view = crate::runtime::kernel::tests::view();
    let named = name("dev#01", "aa01", "telegram", "says-no");
    ask(
        &mut view,
        1,
        named.clone(),
        Vec::new(),
        Request::Get("says-no".into()),
    );
    ask(
        &mut view,
        2,
        named.clone(),
        Vec::new(),
        Request::Set("says-no".into(), Some(b"k".to_vec())),
    );
    for (_, answer) in answers(&mut view, 2) {
        assert_eq!(answer.unwrap_err().code, refusal::SECRET_STORE_REFUSED);
    }
    assert!(!crate::contract::testing::secrets_kept().contains_key(&named));
}
