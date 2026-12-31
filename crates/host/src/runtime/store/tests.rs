use super::*;
use crate::runtime::kernel::Answer;
use futures::FutureExt as _;
use futures::executor::block_on;

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("ducktape-store-{}", rand::random::<u64>()))
}

fn set(key: &str, value: Option<&[u8]>) -> Request {
    Request::Set(key.to_owned(), value.map(<[u8]>::to_vec))
}

fn answered(path: &Path, request: &Request) -> Answer {
    let path = path.to_owned();
    let file = File {
        device: path.clone(),
        path,
        carried: Vec::new(),
        was: Vec::new(),
    };
    step(&file, request)
}

fn step(file: &File, request: &Request) -> Answer {
    block_on(super::step(file, request)).map(|(answer, _)| answer)
}

fn load(path: &Path) -> Kept {
    block_on(super::load(path)).unwrap().unwrap_or_default()
}

fn carry(file: &File) {
    block_on(super::carry(file)).unwrap();
}

fn moved(file: &File) {
    block_on(super::moved(file)).unwrap();
}

fn put(path: &Path, key: &str, value: Option<&[u8]>) -> Answer {
    answered(path, &set(key, value))
}

fn read(path: &Path, key: &str) -> Option<Vec<u8>> {
    wire::decode(&answered(path, &Request::Get(key.to_owned())).unwrap()).unwrap()
}

fn listed(path: &Path, prefix: &str) -> Vec<String> {
    wire::decode(&answered(path, &Request::List(prefix.to_owned())).unwrap()).unwrap()
}

fn refused(operation: &str, payload: &[u8]) -> String {
    Ask::read(Capability::Store, operation, payload)
        .unwrap()
        .unwrap_err()
        .code
}

fn device(config: &Path, chain: &str, program: &str) -> File {
    located(config, chain, Seat::Device, program)
}

fn session(signer: &str, account: Option<Option<u64>>) -> Option<Props> {
    Some(super::super::roster::props(
        true, "dev#01", signer, account, "",
    ))
}

fn on_chain(chain: &str) -> View {
    let mut view = crate::runtime::kernel::tests::view();
    view.connection.chain = chain.into();
    view
}

fn ready(view: &View, signer: &str, account: u64) -> File {
    match file(view, &session(signer, Some(Some(account)))).unwrap() {
        Whose::Ready(file) => file,
        whose => panic!("{whose:?}"),
    }
}

fn replies(view: &mut View, enough: impl Fn(&[wire::Event]) -> bool) -> Vec<wire::Event> {
    let mut changed = view.replies.changes();
    let mut heard = Vec::new();
    futures::executor::block_on(async {
        while !enough(&heard) {
            changed.borrow_and_update();
            view.replies.drain_into(&mut heard);
            if !enough(&heard) {
                changed.changed().await.expect("the store replied");
            }
        }
    });
    heard
}

fn heard_keys(events: &[wire::Event], id: u64) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            wire::Event::Response {
                id: heard,
                result: Ok(key),
                done: false,
            } if *heard == id => Some(wire::decode::<String>(key).unwrap()),
            _ => None,
        })
        .collect()
}

#[test]
fn asks_read_as_their_requests() {
    let key = wire::encode(&"reads".to_owned());
    let pair = wire::encode(&("reads".to_owned(), Some(b"1".to_vec())));
    let file = |request| Some(Ok(Ask::File(request)));
    assert_eq!(
        Ask::read(Capability::Store, "get", &key),
        file(Request::Get("reads".into()))
    );
    assert_eq!(
        Ask::read(Capability::Store, "set", &pair),
        file(set("reads", Some(b"1")))
    );
    assert_eq!(
        Ask::read(Capability::Store, "list", &key),
        file(Request::List("reads".into()))
    );
    assert_eq!(
        Ask::read(Capability::Store, "changes", &[]),
        Some(Ok(Ask::Changes))
    );
    assert_eq!(Ask::read(Capability::Store, "open", &key), None);
    let malformed = methods::refusal::MALFORMED_REQUEST;
    let empty = wire::encode(&String::new());
    assert_eq!(refused("get", &empty), malformed);
    let unnamed = wire::encode(&(String::new(), Some(b"x".to_vec())));
    assert_eq!(refused("set", &unnamed), malformed);
    assert_eq!(refused("list", &[1]), malformed);
    assert_eq!(refused("changes", &key), malformed);
}

#[test]
fn a_request_is_applied_to_the_map_alone() {
    let kept = Kept::from([("a".to_owned(), b"1".to_vec())]);
    let (answer, changed) = applied(kept.clone(), &set("b", Some(b"2")));
    assert_eq!(answer, wire::encode(&()));
    let both = Kept::from([
        ("a".to_owned(), b"1".to_vec()),
        ("b".to_owned(), b"2".to_vec()),
    ]);
    assert_eq!(changed, Some(both));
    assert_eq!(applied(kept.clone(), &set("a", None)).1, Some(Kept::new()));
    assert_eq!(applied(kept.clone(), &set("a", Some(b"1"))).1, None);
    assert_eq!(applied(kept.clone(), &set("z", None)).1, None);
    let (answer, changed) = applied(kept.clone(), &Request::Get("a".into()));
    assert_eq!(
        (answer, changed),
        (wire::encode(&Some(b"1".to_vec())), None)
    );
    let (answer, changed) = applied(kept, &Request::List(String::new()));
    assert_eq!(
        (answer, changed),
        (wire::encode(&vec!["a".to_owned()]), None)
    );
}

#[test]
fn views_and_chains_keep_apart() {
    let config = scratch();
    let chat = path(&config, "dev#01", "chat");
    let forge = path(&config, "dev#01", "forge");
    let other = path(&config, "dev#02", "chat");
    put(&chat, "reads", Some(b"mine")).unwrap();
    assert_eq!(read(&chat, "reads").as_deref(), Some(&b"mine"[..]));
    assert_eq!(read(&forge, "reads"), None);
    assert_eq!(read(&other, "reads"), None);
    assert_ne!(path(&config, "a#b", "chat"), path(&config, "a_23b", "chat"));
    let sly = path(&config, "../..", "../x");
    assert!(sly.starts_with(&config));
    assert_eq!(sly.components().count(), config.components().count() + 2);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn accounts_keep_apart_and_a_key_names_no_path() {
    let config = scratch();
    let ml_dsa = vec!["ab".repeat(1952)];
    let alice = located(&config, "dev#01", Seat::Account(15, &ml_dsa), "chat");
    let bob = located(&config, "dev#01", Seat::Account(18, &[]), "chat");
    let none = device(&config, "dev#01", "chat");
    assert_eq!(none.path, none.device);
    assert_eq!((&alice.device, &bob.device), (&none.device, &none.device));
    assert_ne!(alice.path, bob.path);
    assert!(
        alice
            .path
            .components()
            .all(|part| part.as_os_str().len() <= 255),
        "{}",
        alice.path.display()
    );
    let nothing = wire::encode(&None::<Vec<u8>>);
    assert_eq!(
        step(&alice, &Request::Get("rooms/collapsed".into())).unwrap(),
        nothing,
        "a key too long for a file name carries nothing and refuses nothing"
    );
    put(&alice.path, "rooms/collapsed", Some(b"work")).unwrap();
    assert_eq!(
        step(&alice, &Request::Get("rooms/collapsed".into())).unwrap(),
        wire::encode(&Some(b"work".to_vec())),
        "an account whose key is too long for a file name reads back what it put"
    );
    assert_eq!(read(&bob.path, "rooms/collapsed"), None);
    assert_eq!(read(&none.path, "rooms/collapsed"), None);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn an_accounts_first_open_carries_its_keys_files_the_earlier_key_leading() {
    let config = scratch();
    let keys = vec!["aa01".to_owned(), "bb02".to_owned()];
    let account = located(&config, "dev#01", Seat::Account(15, &keys), "sidebar");
    let (classical, moved) = (&account.carried[0].former, &account.carried[1].former);
    put(classical, "open/a", Some(b"starred")).unwrap();
    put(classical, "open/b", Some(b"kept")).unwrap();
    put(moved, "open/a", Some(b"refilled")).unwrap();
    put(moved, "open/c", Some(b"new")).unwrap();
    carry(&account);
    let carried: Vec<(String, Vec<u8>)> = load(&account.path).into_iter().collect();
    assert_eq!(
        carried,
        [
            ("open/a".to_owned(), b"starred".to_vec()),
            ("open/b".to_owned(), b"kept".to_vec()),
            ("open/c".to_owned(), b"new".to_vec()),
        ]
    );
    assert_eq!(read(classical, "open/a").as_deref(), Some(&b"starred"[..]));
    assert_eq!(read(moved, "open/a").as_deref(), Some(&b"refilled"[..]));
    put(classical, "open/d", Some(b"late")).unwrap();
    put(&account.path, "open/b", None).unwrap();
    carry(&account);
    assert_eq!(read(&account.path, "open/d"), None, "carried once");
    assert_eq!(read(&account.path, "open/b"), None, "a drop stays dropped");
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_key_with_no_file_of_its_own_carries_its_entries_of_the_device_file() {
    let config = scratch();
    let keys = vec!["aa01".to_owned()];
    let account = located(&config, "dev#01", Seat::Account(15, &keys), "chat");
    let kept: [(&str, &[u8]); 5] = [
        ("reads/aa01", b"7"),
        ("notified/aa01", b"9"),
        ("reads/aa010", b"x"),
        ("reads/bb02", b"3"),
        ("emoji", b"e"),
    ];
    for (key, value) in kept {
        put(&account.device, key, Some(value)).unwrap();
    }
    carry(&account);
    assert_eq!(listed(&account.path, ""), ["notified/aa01", "reads/aa01"]);
    assert_eq!(
        load(&account.device).len(),
        kept.len(),
        "the device file stays whole"
    );
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn the_devices_keys_are_the_accounts_only_when_it_signs_with_one() {
    let device = vec!["aa01".to_owned(), "bb02".to_owned()];
    assert_eq!(account_keys(device.clone(), "bb02"), device);
    assert_eq!(account_keys(device, "cc03"), ["cc03"]);
    assert_eq!(account_keys(Vec::new(), "cc03"), ["cc03"]);
}

#[test]
fn list_answers_the_keys_under_a_prefix() {
    let config = scratch();
    let file = path(&config, "dev#01", "chat");
    assert!(listed(&file, "").is_empty());
    for key in ["rooms/work", "emoji", "rooms/all", "roomsy"] {
        put(&file, key, Some(b"1")).unwrap();
    }
    assert_eq!(listed(&file, "rooms/"), ["rooms/all", "rooms/work"]);
    assert_eq!(
        listed(&file, ""),
        ["emoji", "rooms/all", "rooms/work", "roomsy"]
    );
    assert!(listed(&file, "zzz").is_empty());
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn keys_are_dropped_and_kept_across_a_reopen() {
    let config = scratch();
    let file = path(&config, "dev#01", "chat");
    put(&file, "a", Some(b"1")).unwrap();
    put(&file, "b", Some(b"2")).unwrap();
    put(&file, "a", None).unwrap();
    let reopened = load(&file);
    assert_eq!(reopened, Kept::from([("b".to_owned(), b"2".to_vec())]));
    assert_eq!(read(&file, "a"), None);
    let beside: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|entry| *entry != file)
        .collect();
    assert_eq!(beside, [disk::beside(&file, "lock")]);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_get_behind_a_set_reads_it_off_the_window_thread() {
    let config = scratch();
    let file = device(&config, "dev#01", "chat");
    let mut view = crate::runtime::kernel::tests::view();
    for nth in 0..20u64 {
        let value = nth.to_string().into_bytes();
        let kept = Request::Set("reads".into(), Some(value));
        ask(&mut view, 2 * nth, file.clone(), kept);
        let asked = Request::Get("reads".into());
        ask(&mut view, 2 * nth + 1, file.clone(), asked);
    }
    assert!(
        view.pending.is_empty(),
        "answered on the window thread: {:?}",
        view.pending
    );
    let answered = replies(&mut view, |answered| answered.len() >= 40);
    let mut gets: Vec<(u64, Option<Vec<u8>>)> = answered
        .into_iter()
        .filter_map(|event| match event {
            wire::Event::Response { id, result, .. } if id % 2 == 1 => {
                Some((id, wire::decode(&result.unwrap()).unwrap()))
            }
            _ => None,
        })
        .collect();
    gets.sort();
    let want: Vec<_> = (0..20u64)
        .map(|nth| (2 * nth + 1, Some(nth.to_string().into_bytes())))
        .collect();
    assert_eq!(gets, want, "each get reads the set just before it");
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_request_reads_the_file_of_the_account_its_props_name() {
    let view = on_chain("dev#01");
    let alice = ready(&view, "aa01", 15);
    assert!(alice.path.parent().unwrap().ends_with("accounts/15"));
    assert_ne!(alice.path, alice.device);
    assert_eq!(alice.carried.len(), 1);
    assert_eq!(alice.carried[0].key, "aa01");
    let moved = ready(&view, "bb02", 15);
    assert_eq!(moved.path, alice.path, "a new key reads its account's file");
    let Whose::Ready(none) = file(&view, &session("", None)).unwrap() else {
        panic!("no key seated reads the device's file");
    };
    assert_eq!(none.path, none.device);
    assert_eq!(file(&view, &None).unwrap(), Whose::Ready(none));
    assert!(matches!(
        file(&view, &session("aa01", None)).unwrap(),
        Whose::Waiting(_)
    ));
}

#[test]
fn a_request_waits_until_the_session_names_its_account() {
    let mut view = on_chain(&format!("waits#{}", rand::random::<u32>()));
    let get = wire::encode(&"rows".to_owned());
    let unknown = session("aa01", None);
    assert!(answer(
        &mut view,
        Capability::Store,
        "get",
        1,
        &get,
        &unknown
    ));
    assert_eq!(view.store_waiting.0.len(), 1);
    let mut early = Vec::new();
    view.replies.drain_into(&mut early);
    assert!(early.is_empty(), "answered before the account: {early:?}");
    follow(&mut view, &session("aa01", Some(Some(15))));
    assert!(view.store_waiting.0.is_empty());
    let answered = replies(&mut view, |answered| !answered.is_empty());
    let [wire::Event::Response { id: 1, result, .. }] = answered.as_slice() else {
        panic!("{answered:?}");
    };
    assert_eq!(
        wire::decode::<Option<Vec<u8>>>(result.as_ref().unwrap()).unwrap(),
        None
    );
    if let Whose::Ready(file) = file(&view, &session("aa01", Some(Some(15)))).unwrap() {
        let _ = std::fs::remove_dir_all(file.device.parent().unwrap());
    }
}

#[test]
fn a_request_that_waited_is_answered_once_a_node_says_the_key_holds_no_account() {
    let mut view = on_chain(&format!("none#{}", rand::random::<u32>()));
    let get = wire::encode(&"scroll/general".to_owned());
    let unknown = session("aa01", None);
    let asked = answer(&mut view, Capability::Store, "get", 1, &get, &unknown);
    assert!(asked);
    view.sync_props(&unknown);
    assert_eq!(view.store_waiting.0.len(), 1);
    view.sync_props(&session("aa01", Some(None)));
    let heard = replies(&mut view, |heard| !heard.is_empty());
    let [wire::Event::Response { id: 1, result, .. }] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    let kept: Option<Vec<u8>> = wire::decode(result.as_ref().unwrap()).unwrap();
    assert_eq!(kept, None);
}

#[test]
fn a_key_that_holds_no_account_keeps_its_own_and_the_account_it_makes_reads_it() {
    let mut view = on_chain(&format!("joins#{}", rand::random::<u32>()));
    let ml_dsa = "ab".repeat(1952);
    let none = session(&ml_dsa, Some(None));
    let Whose::Ready(keyed) = file(&view, &none).unwrap() else {
        panic!("a key known to hold no account waits for one");
    };
    let Whose::Ready(other) = file(&view, &session("bb02", Some(None))).unwrap() else {
        panic!("a key known to hold no account waits for one");
    };
    assert_ne!(keyed.path, keyed.device);
    assert_ne!(keyed.path, other.path);
    put(&keyed.device, "scroll/general", Some(b"the device's")).unwrap();
    let pair = wire::encode(&("scroll/general".to_owned(), Some(b"7".to_vec())));
    let get = wire::encode(&"scroll/general".to_owned());
    answer(&mut view, Capability::Store, "set", 1, &pair, &none);
    let made = session(&ml_dsa, Some(Some(20)));
    answer(&mut view, Capability::Store, "get", 2, &get, &made);
    let heard = replies(&mut view, |heard| heard.len() == 2);
    let of = |asked: u64| {
        let answers = heard.iter().find_map(|event| match event {
            wire::Event::Response { id, result, .. } if *id == asked => Some(result),
            _ => None,
        });
        answers.unwrap().as_ref().unwrap()
    };
    assert_eq!(of(1), &wire::encode(&()));
    let read_back: Option<Vec<u8>> = wire::decode(of(2)).unwrap();
    assert_eq!(read_back.as_deref(), Some(&b"7"[..]));
    let _ = std::fs::remove_dir_all(keyed.device.parent().unwrap());
}

#[test]
fn a_keys_first_open_carries_what_a_store_kept_per_key_had() {
    let config = scratch();
    let keyed = located(&config, "dev#01", Seat::Key("aa01"), "chat");
    put(&keyed.carried[0].former, "scroll/general", Some(b"7")).unwrap();
    let got = step(&keyed, &Request::Get("scroll/general".into())).unwrap();
    assert_eq!(got, wire::encode(&Some(b"7".to_vec())));
    step(&keyed, &set("scroll/general", Some(b"9"))).unwrap();
    let keys = vec!["aa01".to_owned()];
    let account = located(&config, "dev#01", Seat::Account(15, &keys), "chat");
    let got = step(&account, &Request::Get("scroll/general".into())).unwrap();
    assert_eq!(got, wire::encode(&Some(b"9".to_vec())));
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_key_longer_than_a_file_name_opens_its_set_beside_another_programs() {
    let config = scratch();
    let ml_dsa = "ab".repeat(1952);
    let another = device(&config, "dev#01", "files");
    put(&another.path, "sort", Some(b"name")).unwrap();
    let keys = vec![ml_dsa.clone()];
    for seat in [Seat::Key(&ml_dsa), Seat::Account(15, &keys)] {
        let opened = located(&config, "dev#01", seat, "chat");
        let got = step(&opened, &Request::Get("scroll/general".into())).unwrap();
        assert_eq!(got, wire::encode(&None::<Vec<u8>>));
    }
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn what_a_key_set_last_is_carried_whoever_first_opens_its_accounts_set() {
    let config = scratch();
    let keyed = located(&config, "dev#01", Seat::Key("aa01"), "chat");
    let keys = vec!["aa01".to_owned()];
    let account = located(&config, "dev#01", Seat::Account(15, &keys), "chat");
    let (go, held) = std::sync::mpsc::channel();
    let queue = keyed.device.to_string_lossy().into_owned();
    crate::runtime::kernel::in_order(&queue, move || held.recv().unwrap());
    let setting = queued(keyed, set("draft", Some(b"1")), 0);
    let mut member = std::pin::pin!(value(&account, "draft"));
    assert_eq!(member.as_mut().now_or_never(), None);
    go.send(()).unwrap();
    block_on(setting).unwrap();
    assert_eq!(block_on(member).unwrap().as_deref(), Some(&b"1"[..]));
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn what_a_view_leaves_lies_with_whom_its_store_does() {
    let left = |signer, account| left_beside("dev#01", "chat", &session(signer, account));
    let store = device_store();
    let network = store.join(escaped("dev#01"));
    let kind = crate::runtime::left::THIS_RUN;
    let name = format!("chat.{kind}");
    assert_eq!(
        left_beside("dev#01", "chat", &None),
        Some(network.join(&name))
    );
    assert_eq!(left("aa01", None), None);
    let of_account = accounts(&network, 15).join(&name);
    assert_eq!(left("aa01", Some(Some(15))), Some(of_account));
    let of_key = left("aa01", Some(None)).unwrap();
    assert_eq!(of_key, keys(&network, "aa01").join(&name));

    let root = scratch();
    let there = root.join(of_key.strip_prefix(&store).unwrap());
    std::fs::create_dir_all(&there).unwrap();
    assert_eq!(left_folders(&root, kind), [there]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_set_is_told_to_the_programs_other_instances() {
    let config = scratch();
    let kept = device(&config, "dev#01", "chat");
    let file = Whose::Ready(kept.clone());
    let mut pane = crate::runtime::kernel::tests::view();
    let mut notifier = crate::runtime::kernel::tests::view();
    listen(&mut pane, 1, &file);
    listen(&mut notifier, 1, &file);
    ask(&mut pane, 2, kept.clone(), set("reads", Some(b"3")));
    let heard = replies(&mut notifier, |heard| !heard.is_empty());
    let [
        wire::Event::Response {
            id: 1,
            result: Ok(key),
            done: false,
        },
    ] = heard.as_slice()
    else {
        panic!("{heard:?}");
    };
    assert_eq!(wire::decode::<String>(key).unwrap(), "reads");
    assert_eq!(load(&kept.path)["reads"], b"3", "told once kept");
    let mut own = Vec::new();
    pane.replies.drain_into(&mut own);
    assert!(
        own.iter()
            .all(|event| !matches!(event, wire::Event::Response { id: 1, .. })),
        "the writer heard its own set: {own:?}"
    );
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_set_of_the_value_kept_is_told_to_no_one() {
    let config = scratch();
    let kept = device(&config, "dev#01", "chat");
    let file = Whose::Ready(kept.clone());
    let mut pane = crate::runtime::kernel::tests::view();
    let mut notifier = crate::runtime::kernel::tests::view();
    listen(&mut pane, 1, &file);
    listen(&mut notifier, 1, &file);
    ask(&mut pane, 2, kept.clone(), set("reads", Some(b"3")));
    let heard = replies(&mut notifier, |heard| !heard_keys(heard, 1).is_empty());
    assert_eq!(heard_keys(&heard, 1), ["reads"]);
    ask(&mut pane, 3, kept.clone(), set("reads", Some(b"3")));
    ask(&mut pane, 4, kept.clone(), set("order", Some(b"1")));
    let heard = replies(&mut notifier, |heard| !heard_keys(heard, 1).is_empty());
    assert_eq!(heard_keys(&heard, 1), ["order"]);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_set_is_told_only_to_the_same_accounts_instances() {
    let chain = format!("told#{}", rand::random::<u32>());
    let (mut pane, mut notifier, mut other) =
        (on_chain(&chain), on_chain(&chain), on_chain(&chain));
    let alice = ready(&pane, "aa01", 15);
    let bob = ready(&other, "bb02", 18);
    listen(&mut pane, 1, &Whose::Ready(alice.clone()));
    listen(&mut notifier, 1, &Whose::Ready(alice.clone()));
    listen(&mut other, 1, &Whose::Ready(bob));
    let set_reads = |pane: &mut View, id: u64, value: &[u8]| {
        ask(pane, id, alice.clone(), set("reads", Some(value)));
    };
    set_reads(&mut pane, 2, b"1");
    let heard = replies(&mut notifier, |heard| !heard_keys(heard, 1).is_empty());
    assert_eq!(heard_keys(&heard, 1), ["reads"]);
    let mut theirs = Vec::new();
    other.replies.drain_into(&mut theirs);
    assert!(heard_keys(&theirs, 1).is_empty(), "{theirs:?}");

    follow(&mut other, &session("cc03", Some(Some(15))));
    set_reads(&mut pane, 3, b"2");
    let heard = replies(&mut other, |heard| !heard_keys(heard, 1).is_empty());
    assert_eq!(heard_keys(&heard, 1), ["reads"]);
    if let Some(network) = alice.device.parent() {
        let _ = std::fs::remove_dir_all(network);
    }
}

#[test]
fn the_quit_drain_waits_for_a_queued_set() {
    let config = scratch();
    let file = device(&config, "dev#01", "chat");
    let mut view = crate::runtime::kernel::tests::view();
    let release = crate::runtime::kernel::tests::held(&file.path.to_string_lossy());
    ask(&mut view, 0, file.clone(), set("last", Some(b"word")));
    assert!(!file.path.exists(), "the set waits behind the held job");

    let mut drained = std::pin::pin!(crate::runtime::kernel::drain());
    assert!(
        crate::runtime::kernel::tests::waiting(drained.as_mut()),
        "the drain is done while the set is still queued"
    );
    release.send(()).unwrap();
    futures::executor::block_on(drained);
    assert_eq!(
        load(&file.path),
        Kept::from([("last".to_owned(), b"word".to_vec())])
    );
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_network_moved_on_writes_no_store() {
    let mut view = crate::runtime::kernel::tests::view();
    let network = super::super::roster::Network::new();
    view.connection = network.connection.lock().unwrap().clone();
    view.connection.chain = "other-network#1".into();
    assert!(file(&view, &None).is_ok(), "{:?}", file(&view, &None));
    network.connection.lock().unwrap().rev += 1;
    assert_eq!(
        file(&view, &None).unwrap_err().code,
        methods::refusal::STALE_CONNECTION
    );
}

#[test]
fn a_cut_store_file_reads_as_empty_and_is_set_aside() {
    let config = scratch();
    let file = path(&config, "dev#01", "chat");
    put(&file, "a", Some(b"1")).unwrap();
    std::fs::write(&file, b"").unwrap();
    assert_eq!(read(&file, "a"), None);
    assert!(file.with_extension("borsh.bad").exists());
    assert!(!file.exists());
    put(&file, "a", Some(b"2")).unwrap();
    assert_eq!(read(&file, "a").as_deref(), Some(&b"2"[..]));
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_renamed_programs_files_move_to_its_new_id_once() {
    let config = scratch();
    let seat = Seat::Account(15, &[]);
    let old = located(&config, "dev#01", seat, "renamed");
    put(&old.device, "reads/abcd", Some(b"1")).unwrap();
    put(&old.path, "draft", Some(b"2")).unwrap();
    let mut new = located(&config, "dev#01", seat, "owner/renamed");
    moved(&new);
    assert_eq!(
        read(&new.path, "draft"),
        None,
        "nothing moves without a rename"
    );
    new.was = vec![old.clone()];
    moved(&new);
    assert_eq!(read(&new.device, "reads/abcd"), Some(b"1".to_vec()));
    assert_eq!(read(&new.path, "draft"), Some(b"2".to_vec()));
    assert!(!old.device.exists(), "the old device file is gone");
    assert!(!old.path.exists(), "the old account's file is gone");
    put(&old.path, "draft", Some(b"stale")).unwrap();
    moved(&new);
    assert_eq!(
        read(&new.path, "draft"),
        Some(b"2".to_vec()),
        "a file the new id holds is kept"
    );
    let _ = std::fs::remove_dir_all(&config);
}

#[test]
fn a_renamed_programs_account_reads_what_its_key_kept_under_the_old_id() {
    let config = scratch();
    let keys = vec!["aa01".to_owned()];
    let keyed = located(&config, "dev#01", Seat::Key("aa01"), "renamed");
    put(&keyed.path, "draft", Some(b"1")).unwrap();
    let seat = Seat::Account(15, &keys);
    let now = File {
        was: vec![located(&config, "dev#01", seat, "renamed")],
        ..located(&config, "dev#01", seat, "owner/renamed")
    };
    let got = step(&now, &Request::Get("draft".into())).unwrap();
    assert_eq!(got, wire::encode(&Some(b"1".to_vec())));
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn a_program_renamed_twice_takes_its_newest_old_ids_files() {
    let config = scratch();
    let oldest = device(&config, "dev#01", "first");
    let newer = device(&config, "dev#01", "owner/second");
    put(&oldest.device, "draft", Some(b"oldest")).unwrap();
    put(&newer.device, "draft", Some(b"newer")).unwrap();
    let mut now = device(&config, "dev#01", "owner/third");
    now.was = vec![newer.clone(), oldest.clone()];
    moved(&now);
    assert_eq!(read(&now.device, "draft"), Some(b"newer".to_vec()));
    assert!(!newer.device.exists(), "the newest old file moved");
    assert!(oldest.device.exists(), "an older one is left where it was");
    let _ = std::fs::remove_dir_all(&config);
}

#[test]
fn a_renamed_programs_folder_is_carried_to_its_new_id_once() {
    let root = scratch();
    let old = root.join(escaped("first"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("Local Storage"), b"kept").unwrap();
    let renamed = ["first".to_owned()];
    assert_eq!(
        carried_from(&root, &[], "owner/first"),
        root.join("owner_2ffirst"),
        "no rename, nothing carried"
    );
    assert!(old.exists());
    let to = carried_from(&root, &renamed, "owner/first");
    assert_eq!(std::fs::read(to.join("Local Storage")).unwrap(), b"kept");
    assert!(!old.exists(), "the old folder is gone");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("Local Storage"), b"stale").unwrap();
    carried_from(&root, &renamed, "owner/first");
    assert_eq!(
        std::fs::read(to.join("Local Storage")).unwrap(),
        b"kept",
        "a folder the new id holds is kept"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_closed_pane_stays_for_a_turn_only_while_no_other_has_it() {
    let config = scratch();
    let kept = device(&config, "dev#01", "chat");
    let mut one = crate::runtime::kernel::tests::view();
    let mut other = crate::runtime::kernel::tests::view();
    let elsewhere = block_on(turn_hold(&kept, "room")).unwrap();
    turn(&mut one, 1, kept.clone(), "room".into());
    assert!(crate::runtime::kernel::any_awaited(&one.tasks));
    drop(elsewhere);
    replies(&mut one, |heard| !heard.is_empty());
    turn(&mut other, 1, kept, "room".into());
    assert!(!crate::runtime::kernel::any_awaited(&other.tasks));
    one.tasks.clear();
    replies(&mut other, |heard| !heard.is_empty());
    let _ = std::fs::remove_dir_all(config);
}
