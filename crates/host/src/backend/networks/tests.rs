use super::*;
use crate::runtime::chain_named;
use futures::executor::block_on;

const A: [u8; 32] = [1; 32];
const B: [u8; 32] = [2; 32];

fn node(url: &str, network: &str, genesis: Option<[u8; 32]>) -> RecentEndpoint {
    RecentEndpoint {
        url: url.into(),
        network: network.into(),
        founded: 1,
        genesis,
        signed_in: false,
    }
}

fn reach(url: &str, network: &str, genesis: [u8; 32]) {
    note_endpoint(node(url, network, Some(genesis)), None);
}

fn rail() -> Vec<(String, usize)> {
    (networks().into_iter())
        .map(|record| (record.network, record.nodes.len()))
        .collect()
}

fn urls() -> Vec<String> {
    recent_endpoints()
        .into_iter()
        .map(|node| node.url)
        .collect()
}

/// What an earlier build kept: each fact under a key of its own.
fn before() -> Value {
    let (one, two) = ("01".repeat(32), "02".repeat(32));
    serde_json::json!({
        "appearance": "dark",
        "endpoints": [
            "http://torn",
            { "url": "http://b", "network": "home", "founded": 1, "genesis": two },
            { "url": "http://a", "network": "home", "founded": 1, "genesis": one, "signed_in": true },
            { "url": "http://a2", "network": "home", "founded": 1, "genesis": one },
            { "url": "http://unreached", "network": "far", "founded": 9 },
        ],
        "network_order": [
            { "network": "home", "founded": 1, "genesis": one },
            { "network": "home", "founded": 1, "genesis": two },
        ],
        "network_marks": { &one: "09".repeat(32) },
        "node_access": { "http://a": { "pass": "words", "proof": "ab" } },
        "verification": { "home#01010101": { "http://a": true } },
        "halos_off": ["home#02020202"],
        "device_keys": { "home": "cd" },
        "notify_views": { "chat": "Allow" },
        "push_registrar": { "tokens": {}, "nodes": { "http://a": "home#01010101" } },
    })
}

#[test]
fn what_an_earlier_build_kept_is_read_once_into_one_record_a_chain() {
    edit_prefs(|prefs| *prefs = before());
    let read = networks();
    edit_networks(|_| {});
    let prefs = read_prefs().unwrap();
    let mut left: Vec<&str> = prefs
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    left.sort_unstable();
    assert_eq!(left, ["appearance", "networks", "push_registrar"]);
    assert_eq!(prefs["push_registrar"], serde_json::json!({ "tokens": {} }));
    assert_eq!(
        networks(),
        read,
        "the write kept something else than the read"
    );

    let [first, second, far] = &read[..] else {
        panic!("{read:?}");
    };
    assert_eq!(
        (first.genesis, second.genesis, far.genesis),
        (Some(A), Some(B), None)
    );
    assert_eq!((first.signed_in, second.signed_in), (true, false));
    assert_eq!((first.halo_off, second.halo_off), (false, true));
    assert_eq!((first.picture, second.picture), (Some([9; 32]), None));
    assert_eq!(first.notices["chat"], "Allow");
    assert_eq!(second.notices["chat"], "Allow");
    let kept = &first.nodes[0];
    assert_eq!((kept.url.as_str(), kept.verify), ("http://a", true));
    assert_eq!(kept.access.as_ref().unwrap().pass, "words");
    assert!(!first.nodes[1].verify);
    assert_eq!(
        urls(),
        ["http://b", "http://a", "http://a2", "http://unreached"]
    );

    edit_prefs(|prefs| prefs["endpoints"] = before()["endpoints"].clone());
    edit_networks(|_| {});
    assert_eq!(networks(), read, "the earlier keys were read again");
}

#[test]
fn a_known_network_claims_its_key_directory_ahead_of_one_met_under_its_name() {
    let remotes = &crate::contract::os().dirs().remotes;
    let earlier = remotes.join("settled");
    std::fs::create_dir_all(&earlier).unwrap();
    std::fs::write(earlier.join("network-founded"), "1").unwrap();
    edit_prefs(|prefs| {
        prefs["endpoints"] = serde_json::json!([
            { "url": "http://a", "network": "settled", "founded": 1, "genesis": "01".repeat(32) },
        ]);
    });
    let landed = changed(|_| {});
    assert!(landed.stands(), "the records were not written");
    let of = |genesis: &[u8; 32]| block_on(keyring_of("settled".into(), 1, *genesis)).unwrap();
    assert_eq!(
        of(&B),
        "settled#02020202",
        "another chain took the known one's keys"
    );
    assert_eq!(of(&A), "settled");
}

#[test]
fn a_network_with_the_chain_id_of_a_known_one_is_refused_and_never_kept() {
    let twin = std::array::from_fn(|at| if at < 4 { A[at] } else { 9 });
    assert_eq!(chain_named("home", &twin), chain_named("home", &A));
    reach("http://a", "home", A);
    let refused = block_on(keyring_of("home".into(), 1, twin)).unwrap_err();
    let refused = refused.english();
    assert!(refused.contains("home#01010101"), "{refused}");
    let before = networks();
    note_endpoint(node("http://twin", "home", Some(twin)), None);
    assert_eq!(networks(), before);
}

#[test]
fn a_record_that_does_not_read_is_dropped_and_the_rest_stand() {
    let read = networks_in(&serde_json::json!({ "networks": [
        "torn",
        { "network": 7 },
        { "network": "home", "nodes": [{ "url": "http://a" }], "a later build's": true },
    ] }));
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].nodes[0].url, "http://a");
}

#[test]
fn a_record_kept_with_its_account_alone_stands_and_names_no_holder() {
    let read = networks_in(&serde_json::json!({ "networks": [
        { "network": "home", "account": 18, "nodes": [{ "url": "http://a" }] },
    ] }));
    let [home] = &read[..] else {
        panic!("dropped: {read:?}");
    };
    assert_eq!((home.account, &home.holder), (Some(18), &None));
    assert_eq!(home.face, None, "nobody has said whether it has a picture");
}

#[test]
fn two_networks_of_one_name_keep_their_own_settings_and_forget_leaves_nothing() {
    reach("http://a", "home", A);
    reach("http://b", "home", B);
    let (a, b) = (chain_named("home", &A), chain_named("home", &B));
    save_verification(&a, "http://a", true);
    save_halo_on(&a, false);
    save_notices(&a, |words| {
        words.insert("chat".into(), "Allow".into());
    });
    note_picture(&A, Some([9; 32]));
    note_account("http://a", Some(eddy()));
    let other = networks().pop().unwrap();
    let untouched = NetworkRecord {
        network: "home".into(),
        founded: 1,
        genesis: Some(B),
        nodes: vec![NodeRecord {
            url: "http://b".into(),
            reached: 2,
            ..NodeRecord::default()
        }],
        ..NetworkRecord::default()
    };
    assert_eq!(other, untouched);
    save_verification(&b, "http://a", true);
    assert!(
        !load_verification(&b, "http://a"),
        "a node of another network"
    );

    forget_endpoint("http://a");
    assert_eq!(networks(), [untouched]);
    forget_endpoint("http://b");
    let left = read_prefs().unwrap().to_string();
    assert!(!left.contains("home"), "{left}");
    reach("http://a", "home", A);
    assert!(
        !load_verification(&a, "http://a"),
        "forgotten, it came back verified"
    );
}

fn eddy() -> (u64, Holder) {
    let holder = Holder {
        key: "aa".into(),
        name: "eddy".into(),
    };
    (18, holder)
}

#[test]
fn every_node_of_a_network_shares_its_account_and_a_reconnect_keeps_it() {
    reach("http://a", "home", A);
    note_account("http://a", Some(eddy()));
    reach("http://a2", "home", A);
    reach("http://b", "home", B);
    let signed_in: Vec<bool> = recent_endpoints()
        .iter()
        .map(|node| node.signed_in)
        .collect();
    assert_eq!(signed_in, [false, true, true]);
    let accounts: Vec<Option<(u64, Holder)>> = (networks().into_iter())
        .map(|record| record.account.zip(record.holder))
        .collect();
    assert_eq!(accounts, [Some(eddy()), None]);
    note_face(&A, Some([9; 32]));
    note_face(&B, Some([9; 32]));
    note_account("http://a2", Some(eddy()));
    let faces = || -> Vec<Option<Face>> { networks().iter().map(|record| record.face).collect() };
    let picture = Some([9; 32]);
    assert_eq!(
        faces(),
        [Some(Face { picture }), None],
        "no account is held on the other"
    );
    let (_, holder) = eddy();
    note_account("http://a2", Some((19, holder)));
    assert_eq!(faces(), [None, None], "another account's picture");
    note_face(&A, None);
    assert_eq!(faces()[0], Some(Face { picture: None }), "it has none");
    let kept = serde_json::to_value(networks()).unwrap();
    assert_eq!(
        networks_in(&serde_json::json!({ "networks": kept })),
        networks()
    );
    note_account("http://a2", None);
    assert_eq!(faces(), [None, None]);
    assert!(
        networks()
            .iter()
            .all(|record| !record.signed_in && record.account.is_none())
    );
}

#[test]
fn a_node_that_answers_as_another_network_moves_there_without_its_verify_choice() {
    let (a, b) = (chain_named("home", &A), chain_named("home", &B));
    reach("http://a", "home", A);
    save_verification(&a, "http://a", true);
    reach("http://a", "home", A);
    assert!(
        load_verification(&a, "http://a"),
        "a reconnect dropped the choice"
    );
    reach("http://a", "home", B);
    assert_eq!(networks().len(), 1);
    assert!(!load_verification(&b, "http://a"));
    note_endpoint(node("http://a", "home", Some(A)), Some(true));
    assert!(
        load_verification(&a, "http://a"),
        "the choice made for this attempt was lost"
    );
}

#[test]
fn a_node_known_by_name_alone_joins_its_network_once_it_answers() {
    note_endpoint(node("http://a", "home", None), None);
    note_endpoint(node("http://x", "far", None), None);
    assert_eq!(rail(), [("home".into(), 1), ("far".into(), 1)]);
    reach("http://a", "home", A);
    assert_eq!(
        rail(),
        [("home".into(), 1), ("far".into(), 1)],
        "it moved on the rail"
    );
    assert_eq!(networks()[0].genesis, Some(A));
    reach("http://x", "home", A);
    assert_eq!(rail(), [("home".into(), 2)]);
}

#[test]
fn reaching_moves_a_node_first_and_no_network_on_the_rail() {
    reach("http://a", "alpha", A);
    reach("http://b", "beta", B);
    reach("http://a2", "alpha", A);
    assert_eq!(urls(), ["http://a2", "http://b", "http://a"]);
    assert_eq!(rail(), [("alpha".into(), 2), ("beta".into(), 1)]);
    move_network("http://b", 0);
    assert_eq!(rail(), [("beta".into(), 1), ("alpha".into(), 2)]);
    move_network("http://b", 1);
    assert_eq!(
        rail()[0].0,
        "beta",
        "dropped before the one under it, it moved"
    );
    move_network("http://b", 9);
    assert_eq!(rail()[1].0, "beta");
    reach("http://b", "beta", B);
    assert_eq!(rail()[1].0, "beta");
    assert_eq!(urls()[0], "http://b");
}

#[test]
fn a_row_names_its_network_and_host() {
    let row = node("http://127.0.0.1:36817", "testkit", None);
    assert_eq!(row.label(), "testkit · 127.0.0.1:36817");
}

#[test]
fn a_change_made_again_over_its_own_work_leaves_the_records_as_they_are() {
    const FAR: [u8; 32] = [3; 32];
    let mut records = records_of(vec![
        node("http://a", "home", Some(A)),
        node("http://b", "beta", Some(B)),
    ]);
    let mut twice = |what: &str, change: &dyn Fn(&mut Vec<NetworkRecord>)| {
        change(&mut records);
        let once = records.clone();
        change(&mut records);
        assert_eq!(records, once, "{what}");
    };
    #[cfg(feature = "reach")]
    twice("a node access info names", &|records| {
        add(records, "https://far.invalid", "far")
    });
    let reached = |url: &'static str, network: &'static str, genesis| {
        move |records: &mut Vec<NetworkRecord>| {
            note(records, node(url, network, Some(genesis)), Some(true))
        }
    };
    twice("a node met", &reached("http://b2", "beta", B));
    twice("a node known", &reached("http://a", "home", A));
    twice("a node of another", &reached("http://a", "far", FAR));
}

#[test]
fn a_node_reached_stands_first_though_another_shared_its_place() {
    let tied = [("http://a", "home", A), ("http://b", "beta", B)];
    let mut records = Vec::from(tied.map(|(url, network, genesis)| NetworkRecord {
        network: network.into(),
        genesis: Some(genesis),
        nodes: vec![NodeRecord {
            url: url.into(),
            reached: 1,
            ..NodeRecord::default()
        }],
        ..NetworkRecord::default()
    }));
    for (url, network, genesis) in tied {
        note(&mut records, node(url, network, Some(genesis)), None);
        assert_eq!(recent_of(&records)[0].url, url);
    }
}

#[test]
fn whoever_finds_the_records_moved_finds_that_counted() {
    let moves = moves::Counted::new();
    let is_read_meanwhile = moves.moving(|| {
        let another = std::thread::scope(|scope| scope.spawn(|| !moves.is_held()).join());
        (true, another.unwrap())
    });
    assert!(
        !is_read_meanwhile,
        "another thread read the count of records that had moved already"
    );
    assert_eq!(moves.count(), 1);
    moves.moving(|| (false, ()));
    assert_eq!(moves.count(), 1);
}
