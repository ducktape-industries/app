use super::*;
use futures::executor::block_on;

fn owner<'a>(chain: &'a str, signer: &'a str, program: &'a str) -> Owner<'a> {
    Owner {
        chain,
        signer,
        program,
    }
}

#[test]
fn a_secret_is_named_by_its_network_key_program_and_key_alone() {
    let named = owner("dev#01", "aa01", "telegram").named("dc/2");
    assert_eq!(named, "view-secret:dev_2301:aa01:telegram:dc_2f2");
    for other in [
        owner("dev#02", "aa01", "telegram").named("dc/2"),
        owner("dev#01", "bb02", "telegram").named("dc/2"),
        owner("dev#01", "aa01", "chat").named("dc/2"),
        owner("dev#01", "aa01", "telegram").named("dc/4"),
    ] {
        assert_ne!(other, named);
    }
    assert_ne!(
        owner("a:b", "c", "p").named("k"),
        owner("a", "b:c", "p").named("k")
    );
}

#[test]
fn a_device_with_no_key_store_keeps_no_secret() {
    let named = "view-secret:dev_2301:aa01:telegram:dc_2f2";
    assert!(matches!(
        block_on(read_in(None, named)),
        Err(KeyRefusal::NoStore(_))
    ));
    assert!(matches!(
        block_on(keep_in(None, named, Some(b"k".to_vec()))),
        Err(KeyRefusal::NoStore(_))
    ));
}

#[test]
fn a_secret_is_kept_read_back_and_removed_through_the_shells_store() {
    let named = owner("dev#01", "aa01", "telegram").named("top-kept");
    block_on(keep(&named, Some(b"auth key".to_vec()))).unwrap();
    assert_eq!(block_on(read(&named)).unwrap(), Some(b"auth key".to_vec()));
    block_on(keep(&named, None)).unwrap();
    assert_eq!(block_on(read(&named)).unwrap(), None);
    assert!(!crate::contract::testing::secrets_kept().contains_key(&named));
}

#[test]
fn a_secret_kept_under_a_programs_former_id_moves_to_the_id_it_runs_under_now() {
    let now = owner("dev#01", "aa01", "owner/carried");
    let was = now.named_before("seal/device", &["aa01".to_owned()], &["carried".to_owned()]);
    assert_eq!(
        was,
        [owner("dev#01", "aa01", "carried").named("seal/device")]
    );
    block_on(keep(&was[0], Some(b"device".to_vec()))).unwrap();
    let named = now.named("seal/device");
    block_on(carry(&named, &was)).unwrap();
    assert_eq!(block_on(read(&named)).unwrap(), Some(b"device".to_vec()));
    assert_eq!(block_on(read(&was[0])).unwrap(), None);
    block_on(keep(&was[0], Some(b"stale".to_vec()))).unwrap();
    block_on(carry(&named, &was)).unwrap();
    assert_eq!(block_on(read(&named)).unwrap(), Some(b"device".to_vec()));
    block_on(keep(&was[0], None)).unwrap();
    block_on(keep(&named, None)).unwrap();
}

#[test]
fn a_secret_kept_under_this_devices_earlier_signing_key_moves_to_the_key_it_signs_with_now() {
    let now = owner("dev#01", "bb02", "owner/moved");
    let device = ["aa01".to_owned(), "bb02".to_owned()];
    let was = now.named_before("seal/device", &device, &["moved".to_owned()]);
    assert_eq!(
        was,
        [
            owner("dev#01", "bb02", "moved").named("seal/device"),
            owner("dev#01", "aa01", "owner/moved").named("seal/device"),
            owner("dev#01", "aa01", "moved").named("seal/device"),
        ]
    );
    let named = now.named("seal/device");
    block_on(keep(&was[1], Some(b"device".to_vec()))).unwrap();
    block_on(carry(&named, &was)).unwrap();
    assert_eq!(block_on(read(&named)).unwrap(), Some(b"device".to_vec()));
    assert_eq!(block_on(read(&was[1])).unwrap(), None);
    block_on(keep(&named, None)).unwrap();
}

/// A store in which another instance carries `name` and sets it anew right after this one first reads it.
#[derive(Default)]
struct SetByAnother {
    name: String,
    kept: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
}

impl Secrets for SetByAnother {
    fn get(&self, name: &str) -> rt::Fut<'static, Result<Option<Vec<u8>>, KeyRefusal>> {
        let mut kept = self.kept.lock().unwrap();
        let read = kept.get(name).cloned();
        if name == self.name {
            kept.insert(name.to_owned(), b"newer".to_vec());
        }
        Box::pin(std::future::ready(Ok(read)))
    }

    fn set(&self, name: &str, value: Option<Vec<u8>>) -> rt::Fut<'static, Result<(), KeyRefusal>> {
        let mut kept = self.kept.lock().unwrap();
        match value {
            Some(value) => kept.insert(name.to_owned(), value),
            None => kept.remove(name),
        };
        Box::pin(std::future::ready(Ok(())))
    }
}

#[test]
fn a_secret_another_instance_set_meanwhile_is_never_carried_over() {
    let store = SetByAnother {
        name: "now".into(),
        ..SetByAnother::default()
    };
    block_on(store.set("was", Some(b"older".to_vec()))).unwrap();
    block_on(carry_in(Some(&store), "now", &["was".to_owned()])).unwrap();
    assert_eq!(store.kept.lock().unwrap()["now"], b"newer");
}

#[test]
fn a_change_of_a_secret_waits_for_the_instance_whose_turn_it_is_and_builds_on_what_it_kept() {
    let named = "host-secret:changed-in-turn";
    let more = |word: &'static str| {
        move |kept: Option<Vec<u8>>| Some([kept.unwrap_or_default(), word.into()].concat())
    };
    block_on(change(named, more("one "))).unwrap();
    let another = block_on(turn()).unwrap();
    let mut waits = Box::pin(change(named, more("three")));
    assert!(futures::FutureExt::now_or_never(&mut waits).is_none());
    block_on(keep(named, Some(b"one two ".to_vec()))).unwrap();
    drop(another);
    block_on(waits).unwrap();
    assert_eq!(
        block_on(read(named)).unwrap(),
        Some(b"one two three".to_vec())
    );
    block_on(change(named, |_| None)).unwrap();
    assert_eq!(block_on(read(named)).unwrap(), None);
}

/// A store whose secrets are there and do not open; one is never set anew.
struct Shut;

impl Secrets for Shut {
    fn get(&self, _: &str) -> rt::Fut<'static, Result<Option<Vec<u8>>, KeyRefusal>> {
        let shut = ducktape_locale::Phrase::as_is("shut");
        Box::pin(std::future::ready(Err(KeyRefusal::Denied(shut))))
    }

    fn set(&self, _: &str, _: Option<Vec<u8>>) -> rt::Fut<'static, Result<(), KeyRefusal>> {
        panic!("written over a secret nobody read")
    }
}

#[test]
fn a_secret_that_does_not_open_is_never_written_over() {
    let changed = block_on(change_in(Some(&Shut), "shut", |_| Some(b"new".to_vec())));
    assert!(matches!(changed, Err(KeyRefusal::Denied(_))));
}
