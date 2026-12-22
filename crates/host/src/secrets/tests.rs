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

#[test]
fn a_secret_kept_under_a_programs_former_id_moves_to_the_id_it_runs_under_now() {
    let now = owner("dev#01", "aa01", "owner/carried");
    let was = now.named_before("seal/device", &["aa01".to_owned()], &["carried".to_owned()]);
    assert_eq!(
        was,
        [owner("dev#01", "aa01", "carried").named("seal/device")]
    );
    keep(&was[0], Some(b"device")).unwrap();
    let named = now.named("seal/device");
    carry(&named, &was).unwrap();
    assert_eq!(read(&named).unwrap(), Some(b"device".to_vec()));
    assert_eq!(read(&was[0]).unwrap(), None);
    keep(&was[0], Some(b"stale")).unwrap();
    carry(&named, &was).unwrap();
    assert_eq!(read(&named).unwrap(), Some(b"device".to_vec()));
    keep(&was[0], None).unwrap();
    keep(&named, None).unwrap();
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
    keep(&was[1], Some(b"device")).unwrap();
    carry(&named, &was).unwrap();
    assert_eq!(read(&named).unwrap(), Some(b"device".to_vec()));
    assert_eq!(read(&was[1]).unwrap(), None);
    keep(&named, None).unwrap();
}
