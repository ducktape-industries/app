//! Notifiers against a fake node: what a roster read starts, keeps,
//! replaces and stops, and what one posts with no pane of its program open.
use super::super::seat::tests::{FakeNode, blob_id, packed};
use super::*;
use wire::methods::Notification;

/// A notifier's module, its manifest naming it `name`, declaring
/// `capabilities` (`notify,` and the like) and the target `chat`: its first
/// turn posts `post`, every later one asks nothing.
pub(super) fn notifier_posting(name: &str, capabilities: &str, post: &Notification) -> Vec<u8> {
    notifier_asking(name, capabilities, vec![posting(post)])
}

fn posting(post: &Notification) -> wire::Request {
    wire::Request {
        id: 1,
        kind: "notify.post".into(),
        payload: wire::methods::encode(post),
    }
}

/// [`notifier_posting`], its first turn asking `requests`.
fn notifier_asking(name: &str, capabilities: &str, requests: Vec<wire::Request>) -> Vec<u8> {
    module_asking(name, capabilities, requests, Entries::View)
}

/// A view's module carrying its notifier, as `export_view!` beside
/// `export_notifier!` builds one: the view's manifest names `{name} view`
/// and its entries trap if run; the notifier's manifest names `name`, and
/// its first turn posts `post`.
pub(super) fn view_carrying_notifier_posting(name: &str, post: &Notification) -> Vec<u8> {
    module_asking(name, "notify,", vec![posting(post)], Entries::Notifier)
}

#[test]
fn a_view_is_read_for_a_notifier_only_where_its_lifted_manifest_names_one() {
    const QUIET: &str = "notifier-tests-quiet";
    const NOTIFIES: &str = "notifier-tests-notifies";
    let named = [(
        wire::manifest::NOTIFIER_MANIFEST_SECTION,
        b"notices".as_slice(),
    )];
    let (quiet, notifies) = (
        packed(QUIET, "Quiet", &[]),
        packed(NOTIFIES, "Notifies", &named),
    );
    let codes = [quiet.entry.code, notifies.entry.code];
    let node = FakeNode::new(
        vec![quiet.entry, notifies.entry],
        Vec::new(),
        vec![quiet.code, notifies.code],
    )
    .by_section();
    let network = node.network.clone();
    let read =
        super::super::roster::read_roster(node.asked_of.clone(), &network.roster, &network.seats);
    handle().block_on(read).unwrap();
    for code in &codes {
        let found = handle().block_on(carried(code, false, &node.asked_of));
        assert!(found.unwrap().is_none());
    }
    assert!(!node.lengths_read_of(&codes[0]).contains(&quiet.view));
    assert!(node.lengths_read_of(&codes[1]).contains(&notifies.view));
}

/// The notifier `name`, entered by `entries`: a module of its own
/// (`Entries::View`) or a view's module carrying it (`Entries::Notifier`).
fn module_asking(
    name: &str,
    capabilities: &str,
    requests: Vec<wire::Request>,
    entries: Entries,
) -> Vec<u8> {
    let turn = |requests| {
        let turn = wire::notifier::Turn {
            requests,
            cancels: Vec::new(),
            busy: false,
        };
        let bytes = borsh::to_vec(&turn).unwrap();
        let len = bytes.len() as u32;
        (
            bytes
                .iter()
                .map(|byte| format!("\\{byte:02x}"))
                .collect::<String>(),
            len,
        )
    };
    let (first, first_len) = turn(requests);
    let (then, then_len) = turn(Vec::new());
    let manifest = |name: &str, capabilities: &str| {
        format!(
            "ducktape.view.manifest\\n{name}\\n\\n{capabilities}\\n1\\n{}\\nchat,\\n\\nnone",
            wire::WIRE_LEVEL
        )
    };
    let tick = format!(
        "global.get $n i32.const 1 i32.add global.set $n
            global.get $n i32.const 1 i32.le_u
            if (result i64) i64.const {} else i64.const {} end",
        wire::abi::pack(65536, first_len),
        wire::abi::pack(69632, then_len),
    );
    let (manifests, entry_points) = match entries {
        Entries::View => (
            format!(
                r#"(@custom "{}" "{}")"#,
                wire::manifest::MANIFEST_SECTION,
                manifest(name, capabilities)
            ),
            format!(
                r#"(func (export "init"))
        (func (export "tick") (param i32 i32) (result i64) {tick})"#
            ),
        ),
        Entries::Notifier => (
            format!(
                r#"(@custom "{}" "{}")
        (@custom "{}" "{}")"#,
                wire::manifest::MANIFEST_SECTION,
                manifest(&format!("{name} view"), ""),
                wire::manifest::NOTIFIER_MANIFEST_SECTION,
                manifest(name, capabilities)
            ),
            format!(
                r#"(func (export "init") unreachable)
        (func (export "tick") (param i32 i32) (result i64) unreachable)
        (func (export "snapshot") (result i64) unreachable)
        (func (export "restore") (param i32 i32) (result i64) unreachable)
        (func (export "notify_init"))
        (func (export "notify_tick") (param i32 i32) (result i64) {tick})"#
            ),
        ),
    };
    wat::parse_str(format!(
        r#"(module
        {manifests}
        (memory (export "memory") 2)
        (global $n (mut i32) (i32.const 0))
        (data (i32.const 65536) "{first}")
        (data (i32.const 69632) "{then}")
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        {entry_points})"#
    ))
    .unwrap()
}

/// A program's code blob carrying `notifier` as its notify section, as a
/// founding packs it: a core module of custom sections.
pub(super) fn blob_carrying(notifier: &[u8]) -> Vec<u8> {
    blob_with(crate::backend::views::NOTIFY_SECTION, notifier)
}

/// A program's code blob carrying `data` as its custom section `name`.
fn blob_with(name: &str, data: &[u8]) -> Vec<u8> {
    blob_of(&[(name, data)])
}

/// A program's code blob carrying each of `sections`, in order.
fn blob_of(sections: &[(&str, &[u8])]) -> Vec<u8> {
    fn leb(out: &mut Vec<u8>, mut value: usize) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            out.push(if value == 0 { byte } else { byte | 0x80 });
            if value == 0 {
                return;
            }
        }
    }
    let mut blob = b"\0asm\x01\0\0\0".to_vec();
    for (name, data) in sections {
        let name = name.as_bytes();
        let mut body = Vec::new();
        leb(&mut body, name.len());
        body.extend_from_slice(name);
        body.extend_from_slice(data);
        blob.push(0);
        leb(&mut blob, body.len());
        blob.extend_from_slice(&body);
    }
    blob
}

pub(super) fn mention() -> Notification {
    Notification {
        title: "ada mentioned you".into(),
        body: "look".into(),
        tag: "#general".into(),
        link: String::new(),
        ..Default::default()
    }
}

/// `program` listed with `blob` as its code, as a roster read lists it.
fn listed(program: &str, blob: &[u8]) -> Program {
    Program {
        name: program.into(),
        code: blob_id(blob),
        bare: false,
    }
}

/// `program`'s rows in the app's notification centre.
pub(super) fn rows(program: &str) -> Vec<notify::Entry> {
    notify::center()
        .lock()
        .entries("fake-network#00000000")
        .filter(|entry| entry.program == program)
        .cloned()
        .collect()
}

pub(super) fn allow(program: &str) {
    say(program, "Allow");
}

fn say(program: &str, word: &str) {
    crate::backend::note_endpoint(
        crate::backend::RecentEndpoint {
            url: "http://fake".into(),
            network: "fake-network".into(),
            genesis: Some([0; 32]),
            ..Default::default()
        },
        None,
    );
    crate::backend::save_notices("fake-network#00000000", |words| {
        words.clear();
        words.insert(program.to_owned(), word.to_owned());
    });
}

/// No pane of the program is open, nor ever was: its notifier, started by
/// the roster read, posts, and the centre holds one row for it, raised as
/// one banner, its tag the program's own.
#[test]
fn a_notice_with_no_pane_open_is_one_row_and_one_banner() {
    let _serial = serial();
    let program = "notifier-tests-alone";
    allow(program);
    let blob = blob_carrying(&notifier_posting("Alone", "notify,", &mention()));
    let node = FakeNode::new(
        vec![::programs::Entry {
            program: program.into(),
            code: blob_id(&blob),
            params: Vec::new(),
        }],
        Vec::new(),
        vec![blob.clone()],
    );
    let notifiers = Notifiers::default();
    notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
    let tag = format!("{program}/#general");
    crate::contract::testing::wait_for_banners(|asked| {
        asked.iter().any(|banner| banner.tag == tag)
    });
    // its later turns post nothing more
    std::thread::sleep(Duration::from_millis(100));
    let rows = rows(program);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (rows[0].view.as_str(), rows[0].title.as_str(), rows[0].count),
        ("Alone", "ada mentioned you", 1)
    );
    let asked: Vec<_> = crate::contract::testing::banners_asked()
        .into_iter()
        .filter(|banner| banner.tag == tag)
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        !lock(&node.network.seats)
            .keys()
            .any(|(seated, _)| *seated == program),
        "no pane, no seat"
    );
    assert_eq!(notifiers.running(), [program]);
}

/// The program's notices, posted by the notifier `blob` carries with no
/// pane open: what the centre holds for it once its banner is raised.
fn posted_alone(program: &str, blob: Vec<u8>) -> Vec<notify::Entry> {
    allow(program);
    let node = FakeNode::new(
        vec![::programs::Entry {
            program: program.into(),
            code: blob_id(&blob),
            params: Vec::new(),
        }],
        Vec::new(),
        vec![blob.clone()],
    );
    let notifiers = Notifiers::default();
    notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
    let tag = format!("{program}/#general");
    crate::contract::testing::wait_for_banners(|asked| {
        asked.iter().any(|banner| banner.tag == tag)
    });
    assert_eq!(notifiers.running(), [program]);
    rows(program)
}

/// A program whose view's module carries its notifier runs it as the
/// program's notifier with no pane open: entered by the notifier's
/// entries (the view's `init` and `tick` trap if run) and named by the
/// notifier's own manifest, not the view's.
#[test]
fn a_notifier_in_its_views_module_posts_with_no_pane_open() {
    let _serial = serial();
    let program = "notifier-tests-in-the-view";
    let view = view_carrying_notifier_posting("In the view", &mention());
    let blob = blob_with(crate::backend::views::VIEW_SECTION, &view);
    let rows = posted_alone(program, blob);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (rows[0].view.as_str(), rows[0].title.as_str()),
        ("In the view", "ada mentioned you")
    );
}

/// Code carrying both forms, its view's module with the notifier in it and
/// an older `ducktape.notify` module, runs the one in its view alone.
#[test]
fn code_carrying_both_forms_runs_the_notifier_in_its_view() {
    let _serial = serial();
    let program = "notifier-tests-both-forms";
    let view = view_carrying_notifier_posting("In the view", &mention());
    let apart = notifier_posting("Apart", "notify,", &mention());
    let blob = blob_of(&[
        (crate::backend::views::VIEW_SECTION, &view),
        (crate::backend::views::NOTIFY_SECTION, &apart),
    ]);
    let rows = posted_alone(program, blob);
    let views: Vec<&str> = rows.iter().map(|row| row.view.as_str()).collect();
    assert_eq!(views, ["In the view"]);
}

/// However many roster reads list the program (one each block), one
/// notifier runs for it: one post, not one per read. Other code listed
/// replaces it, and the program leaving the roster stops it.
#[test]
fn one_notifier_runs_per_program_until_its_code_moves() {
    let program = "notifier-tests-one";
    let first = blob_carrying(&notifier_posting("One", "notify,", &mention()));
    let next = blob_carrying(&notifier_posting("One v2", "notify,", &mention()));
    let entry = |blob: &[u8]| ::programs::Entry {
        program: program.into(),
        code: blob_id(blob),
        params: Vec::new(),
    };
    let node = FakeNode::new(
        vec![entry(&first)],
        Vec::new(),
        vec![first.clone(), next.clone()],
    );
    let store = tempfile::tempdir().unwrap();
    let raised = Arc::new(Raised::default());
    let recipient = Arc::new(recipient(2, store.path().to_owned(), raised.clone()));
    let rows = || {
        recipient
            .center
            .lock()
            .entries("fake-network#00000000")
            .cloned()
            .collect::<Vec<_>>()
    };
    let notifiers = Notifiers {
        recipient: Some(recipient.clone()),
        ..Notifiers::default()
    };
    notifiers.reconcile(&node.asked_of, &[listed(program, &first)]);
    raised.wait_for(1);
    let first_run = lock(&notifiers.running)[program].stop.clone();
    // the reads that follow, one a block, find it running
    for _ in 0..2 {
        notifiers.reconcile(&node.asked_of, &[listed(program, &first)]);
        assert!(first_run.same_channel(&lock(&notifiers.running)[program].stop));
    }
    assert_eq!(rows()[0].count, 1, "one notifier, one post");
    assert_eq!(notifiers.running(), [program]);

    // a new deployment: the new code's notifier posts under the same tag
    notifiers.reconcile(&node.asked_of, &[listed(program, &next)]);
    raised.wait_for(2);
    assert_eq!(rows()[0].view, "One v2");
    assert_eq!(rows()[0].count, 2);
    assert!(*first_run.borrow(), "the old notifier stopped");
    assert!(!first_run.same_channel(&lock(&notifiers.running)[program].stop));
    assert_eq!(notifiers.running(), [program]);

    notifiers.reconcile(&node.asked_of, &[]);
    assert!(notifiers.running().is_empty());
}

/// The programs a roster read lists are looked into one after another, on
/// one thread: however many it lists, the node is asked for one blob at a
/// time (each held back here until the node goes), never one per program
/// at once.
#[test]
fn a_rosters_programs_are_looked_into_one_at_a_time() {
    let node = FakeNode::new(Vec::new(), Vec::new(), Vec::new());
    let programs: Vec<Program> = (0..3)
        .map(|n| {
            let program = format!("notifier-tests-one-at-a-time-{n}");
            listed(&program, program.as_bytes())
        })
        .collect();
    let notifiers = Notifiers::default();
    notifiers.reconcile(&node.asked_of, &programs);
    node.wait_for_held(|held| held > 0);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(node.held(), (1, 1), "one blob asked at a time");
}

/// A program whose notices the person blocked runs no notifier; one let
/// through again does.
#[test]
fn a_blocked_program_runs_no_notifier() {
    let program = "notifier-tests-blocked";
    let blob = blob_carrying(&notifier_posting("Blocked", "notify,", &mention()));
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
    say(program, "Block");
    let notifiers = Notifiers::default();
    notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
    assert!(notifiers.running().is_empty());
    allow(program);
    notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
    assert_eq!(notifiers.running(), [program]);
}

/// A view-only entry (its blob the view itself) wants its notifier run as a
/// program does, unless the person blocked it.
#[test]
fn a_view_only_entry_wants_its_notifier_as_a_program_does() {
    let entry = |name: &str, bare: bool| Program {
        name: name.into(),
        code: blob_id(name.as_bytes()),
        bare,
    };
    let listed = [
        entry("notifier-tests-program", false),
        entry("notifier-tests-view", true),
        entry("notifier-tests-blocked-view", true),
    ];
    let wanted = wanted(&listed, &["notifier-tests-blocked-view".to_owned()]);
    let mut names: Vec<&str> = wanted.keys().copied().collect();
    names.sort();
    assert_eq!(names, ["notifier-tests-program", "notifier-tests-view"]);
    assert_eq!(wanted["notifier-tests-view"], (listed[1].code, true));
    assert_eq!(wanted["notifier-tests-program"], (listed[0].code, false));
}

/// A notifier that opens a socket runs wherever a person is at the host, a
/// desktop's followed networks included, and never on one with no one at it.
#[test]
fn a_socket_notifier_runs_only_where_someone_is_at_the_host() {
    let sockets = [Capability::Notify, Capability::Socket];
    assert!(!opens_a_socket_on_a_host_with_no_one_at_it(&sockets, false));
    assert!(opens_a_socket_on_a_host_with_no_one_at_it(&sockets, true));
    assert!(!opens_a_socket_on_a_host_with_no_one_at_it(
        &[Capability::Notify],
        true
    ));
    let network = crate::runtime::Network::new();
    let connection = lock(&network.connection).clone();
    let bytes = notifier_posting("Sockets", "notify,socket,", &mention());
    let started = handle().block_on(View::notifier(
        "notifier-tests-socket",
        Code::of(&bytes),
        Entries::View,
        &connection,
    ));
    assert!(started.is_ok(), "{:?}", started.err());
}

/// A notifier runs with no one in front of it: one declaring what a press
/// or a yes admits is refused before it starts.
#[test]
fn a_notifier_declaring_what_needs_a_person_is_refused() {
    let network = crate::runtime::Network::new();
    let connection = lock(&network.connection).clone();
    for capability in ["link,", "op,", "clipboard,", "invite,"] {
        let bytes = notifier_posting("Pushy", &format!("notify,{capability}"), &mention());
        let refused = handle()
            .block_on(View::notifier(
                "notifier-tests-pushy",
                Code::of(&bytes),
                Entries::View,
                &connection,
            ))
            .err()
            .unwrap_or_else(|| panic!("{capability} started"));
        assert!(refused.contains("no one in front of it"), "{refused}");
    }
    let bytes = notifier_posting("Quiet", "notify,store,", &mention());
    let quiet = handle().block_on(View::notifier(
        "notifier-tests-quiet",
        Code::of(&bytes),
        Entries::View,
        &connection,
    ));
    assert!(quiet.is_ok(), "{:?}", quiet.err());
}

/// In a view's module, what the notifier may ask is its own manifest's,
/// never the view's: one declaring `op` there is refused, whatever the view
/// beside it declares.
#[test]
fn a_notifier_in_its_views_module_is_judged_by_its_own_manifest() {
    let network = crate::runtime::Network::new();
    let connection = lock(&network.connection).clone();
    let pushy = module_asking("Pushy", "notify,op,", Vec::new(), Entries::Notifier);
    let refused = handle()
        .block_on(View::notifier(
            "notifier-tests-pushy-in-view",
            Code::of(&pushy),
            Entries::Notifier,
            &connection,
        ))
        .err()
        .expect("op started");
    assert!(refused.contains("no one in front of it"), "{refused}");
    let quiet = module_asking("Quiet", "notify,store,", Vec::new(), Entries::Notifier);
    let started = handle().block_on(View::notifier(
        "notifier-tests-quiet-in-view",
        Code::of(&quiet),
        Entries::Notifier,
        &connection,
    ));
    let started = started.expect("starts");
    assert_eq!(started.listing.name, "Quiet");
    assert_eq!(started.notifier, Some(Entries::Notifier));
}

#[test]
fn a_notifier_whose_own_manifest_cannot_be_read_is_not_started() {
    let network = crate::runtime::Network::new();
    let connection = lock(&network.connection).clone();
    let broken = module_asking("Broken", "notify", Vec::new(), Entries::Notifier);
    let refused = handle()
        .block_on(View::notifier(
            "notifier-tests-broken-in-view",
            Code::of(&broken),
            Entries::Notifier,
            &connection,
        ))
        .err()
        .expect("an unreadable manifest started");
    assert!(refused.contains("manifest cannot be read"), "{refused}");
}

/// Banners a test reads back: each notice raised, as a channel sends it.
#[derive(Default)]
struct Raised {
    notices: Mutex<Vec<notify::Notice>>,
    posted: std::sync::Condvar,
}

impl Raised {
    fn wait_for(&self, count: usize) {
        drop(
            self.posted
                .wait_while(self.notices.lock().unwrap(), |notices| {
                    notices.len() < count
                })
                .unwrap(),
        );
    }
}

impl crate::contract::Banners for Raised {
    fn post(&self, notice: &notify::Notice, _: Option<notify::Click>) -> bool {
        self.notices.lock().unwrap().push(notice.clone());
        self.posted.notify_all();
        true
    }

    fn withdraw(&self, _: &str, _: &str) {}
}

/// An account a host with no screen carries notices for, its store under
/// `store` and its notices raised on `raised`: what pushd hands
/// `notify_for`.
fn recipient(account: u64, store: PathBuf, raised: Arc<Raised>) -> Recipient {
    let session = super::super::props(true, "fake-network#00000000", "ab", Some(account), "");
    Recipient {
        session: tokio::sync::watch::channel(Some(session)).0,
        store,
        center: notify::CenterHandle::default(),
        settings: Some(Settings {
            banners: true,
            in_front: false,
            views: Default::default(),
            unasked: Some(Permission::Allow),
        }),
        banners: raised,
        said: futures::channel::mpsc::unbounded().0,
        reader: None,
    }
}

/// A host with no screen runs a program's notifier once per account it
/// carries notices for: each one's notice goes into its own account's
/// centre and out its channel, with the program's words, tag and link,
/// never into the app's centre; and each keeps its store under its own
/// account's, so two accounts on one network and program never share a
/// file (chat keeps what it announced there).
#[test]
fn each_recipient_has_its_own_notices_and_store() {
    let program = "notifier-tests-recipients";
    let post = Notification {
        link: "duck://fake-network-00000000/chat/general/7".into(),
        ..mention()
    };
    let posting = wire::Request {
        id: 1,
        kind: "notify.post".into(),
        payload: wire::methods::encode(&post),
    };
    let keeping = wire::Request {
        id: 2,
        kind: "store.set".into(),
        payload: wire::methods::encode(&("notified".to_owned(), Some(b"7".to_vec()))),
    };
    let blob = blob_carrying(&notifier_asking(
        "Each",
        "notify,store,",
        vec![posting, keeping],
    ));
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
    let stores = tempfile::tempdir().unwrap();
    let accounts = [2u64, 3];
    let mut sets: Vec<_> = accounts
        .iter()
        .map(|account| {
            let raised = Arc::new(Raised::default());
            let store = stores.path().join(account.to_string());
            let (said, heard) = futures::channel::mpsc::unbounded();
            let notifiers = Notifiers {
                recipient: Some(Arc::new(Recipient {
                    said,
                    ..recipient(*account, store.clone(), raised.clone())
                })),
                ..Notifiers::default()
            };
            notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
            (raised, store, notifiers, heard)
        })
        .collect();
    for (raised, store, _, heard) in &mut sets {
        use futures::StreamExt as _;
        let (posted, intent) = futures::executor::block_on(heard.next()).unwrap();
        assert_eq!(posted, program);
        assert!(matches!(intent, Intent::Notified));
        raised.wait_for(1);
        let file = store
            .join("fake-network_2300000000")
            .join("accounts")
            .join(store.file_name().unwrap())
            .join(format!("{program}.borsh"));
        let (tell, told) = std::sync::mpsc::channel();
        kernel::in_order(&file.to_string_lossy(), move || tell.send(()).unwrap());
        told.recv().unwrap();
        assert!(file.exists(), "the notifier kept its store");
        let raised = raised.notices.lock().unwrap();
        assert_eq!(raised.len(), 1, "{raised:?}");
        assert_eq!(
            (
                &raised[0].program[..],
                &raised[0].tag[..],
                &raised[0].link[..]
            ),
            (program, &format!("{program}/#general")[..], &post.link[..])
        );
    }
    assert!(rows(program).is_empty(), "the app's centre heard of it");
    let kept = std::fs::read_dir(stores.path()).unwrap().count();
    assert_eq!(kept, 2, "one store per account");
}

/// A notifier that declares `recipient` runs once for every account a
/// fanned set holds and tells each in its own name: each account's notice
/// goes into its centre and out its channel, its store is its own, and a
/// set of one account leaves that notifier out.
#[test]
fn one_fanned_notifier_tells_each_account_in_its_own_name() {
    let program = "notifier-tests-fanned";
    let post = Notification {
        link: "duck://fake-network-00000000/chat/general/7".into(),
        ..mention()
    };
    let addressed = |id: u64, account: u64, kind: &str, payload: Vec<u8>| wire::Request {
        id,
        kind: "recipient.call".into(),
        payload: wire::methods::encode(&wire::methods::Addressed {
            account,
            kind: kind.into(),
            payload,
        }),
    };
    let keep = || wire::methods::encode(&("notified".to_owned(), Some(b"7".to_vec())));
    let accounts = [2u64, 3];
    let requests = accounts
        .iter()
        .enumerate()
        .flat_map(|(at, account)| {
            let at = at as u64 * 2;
            [
                addressed(at + 1, *account, "store.set", keep()),
                addressed(
                    at + 2,
                    *account,
                    "notify.post",
                    wire::methods::encode(&post),
                ),
            ]
        })
        .collect();
    let blob = blob_carrying(&notifier_asking(
        "Fanned",
        "recipient,notify,store,",
        requests,
    ));
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
    let stores = tempfile::tempdir().unwrap();
    let mut heard = Vec::new();
    let mut each = std::collections::BTreeMap::new();
    for account in accounts {
        let raised = Arc::new(Raised::default());
        let store = stores.path().join(account.to_string());
        let (said, hears) = futures::channel::mpsc::unbounded();
        let recipient = Arc::new(Recipient {
            said,
            ..recipient(account, store.clone(), raised.clone())
        });
        each.insert(account, recipient);
        heard.push((raised, store, hears));
    }
    let fanout = Arc::new(tokio::sync::watch::channel(each).0);
    let shared = stores.path().join("shared");
    let fanned = Notifiers {
        recipient: Some(Arc::new(recipient(1, shared, Arc::new(Raised::default())))),
        fanout: Some(fanout),
        runs: Runs::Fanned,
        ..Notifiers::default()
    };
    fanned.reconcile(&node.asked_of, &[listed(program, &blob)]);
    for (raised, store, hears) in &mut heard {
        use futures::StreamExt as _;
        let (posted, intent) = futures::executor::block_on(hears.next()).unwrap();
        assert_eq!(posted, program);
        assert!(matches!(intent, Intent::Notified));
        raised.wait_for(1);
        let file = store
            .join("fake-network_2300000000")
            .join("accounts")
            .join(store.file_name().unwrap())
            .join(format!("{program}.borsh"));
        let (tell, told) = std::sync::mpsc::channel();
        kernel::in_order(&file.to_string_lossy(), move || tell.send(()).unwrap());
        told.recv().unwrap();
        assert!(file.exists(), "each account keeps its own store");
        assert_eq!(raised.notices.lock().unwrap().len(), 1);
    }
    assert_eq!(fanned.running(), vec![program]);
}

#[test]
fn a_host_carrying_many_accounts_runs_each_notifier_as_its_manifest_asks() {
    let fanned = [Capability::Notify, Capability::Recipient];
    let own = [Capability::Notify];
    assert!(Runs::Every.takes(&fanned) && Runs::Every.takes(&own));
    assert!(Runs::Fanned.takes(&fanned) && !Runs::Fanned.takes(&own));
    assert!(!Runs::Unfanned.takes(&fanned) && Runs::Unfanned.takes(&own));
}

/// The tests that post into the app's centre, one at a time: the fake
/// chain's log there is the process's.
pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    lock(&SERIAL)
}

/// A notifier in a blob the cache does not hold yet is streamed off the
/// node into the cache with no copy of a piece on the loading thread: it
/// never asks for a block anywhere near the size of a piece the connection
/// read (here up to ~400 KB; the connection's own setup asks for a few
/// KB). glibc keeps such a block in the thread's arena once it is freed,
/// and a set's cold start left megabytes so.
#[test]
fn a_cold_notifier_read_holds_no_piece_on_its_thread() {
    use crate::backend::blobs::kept_path;
    use crate::backend::views::notifier_of;
    let notifier = vec![7; 1 << 20];
    let blob = blob_carrying(&notifier);
    let code = blob_id(&blob);
    let _ = std::fs::remove_file(kept_path(&code));
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob]);
    let client = node.asked_of.client.clone().unwrap();
    let (read, largest) = largest::watching(|| handle().block_on(notifier_of(&client, &code)));
    let _ = std::fs::remove_file(kept_path(&code));
    assert_eq!(read.unwrap().as_deref(), Some(&notifier[..]));
    assert!(
        largest < 64 << 10,
        "the reading thread asked for {largest} bytes at once"
    );
}

/// A view read cold, off the node, holds no blob in this process's heap:
/// the blob is streamed into the cache and mapped there, and the view is
/// handed on as a part of that map, with where it lies in the file for the
/// compile apart to read there. Before, the blob was read back whole and
/// the view copied out of it (here a 2 MiB block on the reading thread):
/// a megabytes-sized block freed raises glibc's thresholds for giving
/// memory back, for the whole process and for good.
#[test]
fn a_cold_view_read_holds_no_blob_in_the_heap() {
    use crate::backend::blobs::kept_path;
    use crate::backend::views::{VIEW_SECTION, view_of};
    let view = vec![7; 2 << 20];
    let blob = blob_with(VIEW_SECTION, &view);
    let id = blob_id(&blob);
    let kept = kept_path(&id);
    let _ = std::fs::remove_file(&kept);
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob]);
    let client = node.asked_of.client.clone().unwrap();
    let (read, largest) =
        largest::watching(|| handle().block_on(view_of(&client, &id, false, || {})));
    let _ = std::fs::remove_file(&kept);
    assert!(
        largest < 64 << 10,
        "the reading thread asked for {largest} bytes at once"
    );
    let (read, from) = read.unwrap().expect("the blob carries a view");
    assert_eq!((&*read, from), (&view[..], "node"));
    let (file, at) = read.code().file.expect("no file for a compile apart");
    assert_eq!(
        (file, at > 0),
        (kept.as_path(), true),
        "the view's own place"
    );
}

/// The largest block this thread asks the allocator for inside
/// [`largest::watching`]; every other ask passes straight to the system's.
pub(super) mod largest {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static LARGEST: Cell<Option<usize>> = const { Cell::new(None) };
    }

    fn asked(size: usize) {
        let _ = LARGEST.try_with(|largest| {
            if let Some(seen) = largest.get() {
                largest.set(Some(seen.max(size)));
            }
        });
    }

    pub(super) struct Largest;

    // SAFETY: each call is the system allocator's, passed on as it came
    unsafe impl GlobalAlloc for Largest {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            asked(layout.size());
            // SAFETY: the caller's contract, passed on
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            asked(layout.size());
            // SAFETY: the caller's contract, passed on
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            asked(new_size);
            // SAFETY: the caller's contract, passed on
            unsafe { System.realloc(ptr, layout, new_size) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: the caller's contract, passed on
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    /// `run`, and the largest block it asked for on this thread.
    pub(in crate::runtime::notifier) fn watching<T>(run: impl FnOnce() -> T) -> (T, usize) {
        LARGEST.set(Some(0));
        let ran = run();
        (ran, LARGEST.replace(None).unwrap_or(0))
    }
}

#[global_allocator]
static ALLOCATOR: largest::Largest = largest::Largest;

#[test]
fn a_new_key_on_the_session_starts_the_notifier_again_under_it() {
    use futures::StreamExt as _;
    let program = "notifier-tests-rekey";
    let posting = wire::Request {
        id: 1,
        kind: "notify.post".into(),
        payload: wire::methods::encode(&mention()),
    };
    let keeping = wire::Request {
        id: 2,
        kind: "store.set".into(),
        payload: wire::methods::encode(&("notified".to_owned(), Some(b"7".to_vec()))),
    };
    let blob = blob_carrying(&notifier_asking(
        "Rekey",
        "notify,store,",
        vec![posting, keeping],
    ));
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
    let store = tempfile::tempdir().unwrap();
    let (said, mut heard) = futures::channel::mpsc::unbounded();
    let recipient = Arc::new(Recipient {
        said,
        ..recipient(2, store.path().to_owned(), Arc::new(Raised::default()))
    });
    let notifiers = Notifiers {
        recipient: Some(recipient.clone()),
        ..Notifiers::default()
    };
    notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
    let network = store.path().join("fake-network_2300000000");
    let kept = || {
        let file = network
            .join("accounts")
            .join("2")
            .join(format!("{program}.borsh"));
        let (tell, told) = std::sync::mpsc::channel();
        kernel::in_order(&file.to_string_lossy(), move || tell.send(()).unwrap());
        told.recv().unwrap();
        file.exists()
    };
    assert!(futures::executor::block_on(heard.next()).is_some());
    assert!(kept());
    recipient.session.send_replace(Some(super::super::props(
        true,
        "fake-network#00000000",
        "cd",
        Some(2),
        "",
    )));
    let (posted, intent) = futures::executor::block_on(heard.next()).unwrap();
    assert_eq!(posted, program);
    assert!(
        matches!(intent, Intent::Notified),
        "a fresh instance's first turn"
    );
    assert!(kept(), "the fresh instance keeps its account's store");
    assert!(
        !network.join("cd").exists(),
        "nothing is kept under the new key"
    );
    notifiers.reconcile(&node.asked_of, &[]);
}

/// A stop drops what the notifier is in, wherever it waits: the view it runs goes with it, and the call that never returned.
#[test]
fn a_stop_ends_a_notifier_that_never_answers() {
    let held = Arc::new(());
    let running = held.clone();
    let never = async move {
        let _running = running;
        std::future::pending::<()>().await;
    };
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let run = Running {
        code: abi::BlobId::Sha256([0; 32]),
        rev: 0,
        stop,
    };
    let ended = handle().spawn(until_stopped(stopped, never));
    drop(run);
    assert_eq!(handle().block_on(ended).expect("ran"), None);
    assert_eq!(Arc::strong_count(&held), 1);
}
