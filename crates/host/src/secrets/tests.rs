use super::*;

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
    assert!(matches!(read_in(None, named), Err(KeyRefusal::NoStore(_))));
    assert!(matches!(
        keep_in(None, named, Some(b"k")),
        Err(KeyRefusal::NoStore(_))
    ));
}

#[test]
fn a_secret_is_kept_read_back_and_removed_through_the_shells_store() {
    let named = owner("dev#01", "aa01", "telegram").named("top-kept");
    keep(&named, Some(b"auth key")).unwrap();
    assert_eq!(read(&named).unwrap(), Some(b"auth key".to_vec()));
    keep(&named, None).unwrap();
    assert_eq!(read(&named).unwrap(), None);
    assert!(!crate::contract::testing::secrets_kept().contains_key(&named));
}
