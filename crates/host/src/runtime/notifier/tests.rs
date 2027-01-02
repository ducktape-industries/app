//! Notifiers against a fake node: what a roster read starts, keeps,
//! replaces and stops, and what one posts with no pane of its program open.
use super::super::seat::tests::{FakeNode, blob_id, packed};
use super::*;
use wire::methods::Notification;

/// A view's module carrying its notifier, as `export_view!` beside
/// `export_notifier!` builds one: the view's manifest names `{name} view`
/// and its entries trap if run; the notifier's names `name`, declaring
/// `capabilities` (`notify,` and the like) and the target `chat`, and its
/// first turn posts `post`, every later one asks nothing.
pub(in crate::runtime) fn notifier_posting(
    name: &str,
    capabilities: &str,
    post: &Notification,
) -> Vec<u8> {
    notifier_asking(name, capabilities, vec![posting(post)])
}

fn posting(post: &Notification) -> wire::Request {
    wire::Request {
        id: 1,
        kind: "notify.post".into(),
        payload: wire::encode(post),
    }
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
    let views = codes.map(|code| (code, false)).to_vec();
    let ahead = handle().block_on(read_ahead(views, &node.asked_of));
    for code in &codes {
        let found = NOTIFIER.carried(code, false, ahead.as_ref(), &node.asked_of);
        let found = handle().block_on(found);
        assert!(found.unwrap().is_none());
    }
    assert!(!node.lengths_read_of(&codes[0]).contains(&quiet.view));
    assert!(node.lengths_read_of(&codes[1]).contains(&notifies.view));
}

/// A listed program that notifies, its code at the node alone, and a pane that waits for the bytes of its own.
struct BesideAPane {
    node: FakeNode,
    listed: [Program; 1],
    view: u64,
    pane: Arc<Mutex<super::super::seat::Mounted>>,
}

const PANES: &str = "notifier-tests-pane";

type EndsAWait = fn(&BesideAPane);

impl BesideAPane {
    fn new(program: &str) -> Self {
        let named = [(
            wire::manifest::NOTIFIER_MANIFEST_SECTION,
            b"notices".as_slice(),
        )];
        let notifies = packed(program, program, &named);
        let listed = [listed(program, &notifies.code)];
        let entries = vec![notifies.entry];
        let node = FakeNode::new(entries, Vec::new(), vec![notifies.code]).by_section();
        let pane = super::super::seat::Mounted::seat();
        lock(&pane).instance = 7;
        let beside = Self {
            node,
            listed,
            view: notifies.view,
            pane: pane.clone(),
        };
        beside.reads_the_list();
        lock(&beside.node.network.seats).insert((PANES, 7), pane);
        beside
    }

    fn reads_the_list(&self) {
        let network = &self.node.network;
        let asked_of = self.node.asked_of.clone();
        let read = super::super::roster::read_roster(asked_of, &network.roster, &network.seats);
        handle().block_on(read).unwrap();
    }

    fn starts(&self) -> impl Future<Output = ()> + use<> {
        let notifiers = &self.node.network.notifiers;
        let starting = notifiers.starting(&self.node.asked_of, &self.listed);
        starting.expect("nothing to start")
    }

    async fn the_pane_is_waited_for(&self) {
        while lock(&self.pane).wake.receiver_count() == 0 {
            tokio::task::yield_now().await;
        }
    }

    fn the_panes_code_does_not_come(&self) {
        let load = super::super::seat::Load {
            program: PANES,
            seat: self.pane.clone(),
            generation: 0,
            asked_of: self.node.asked_of.clone(),
            code: None,
        };
        load.land(|_, _| {
            Err(Unloaded {
                hash: None,
                failure: Failure::NotHeld,
            })
        });
    }

    fn views_read(&self) -> usize {
        let lengths = self.node.lengths_read_of(&self.listed[0].code);
        lengths.iter().filter(|len| **len == self.view).count()
    }
}

#[test]
fn a_notifiers_code_is_asked_of_the_node_once_no_pane_waits_for_its_own() {
    let ends: [(&str, EndsAWait); 4] = [
        ("its-bytes-came", |beside| {
            lock(&beside.pane).show(0, Slot::Listed)
        }),
        (
            "they-did-not-come",
            BesideAPane::the_panes_code_does_not_come,
        ),
        ("its-program-left", |beside| lock(&beside.pane).retire()),
        ("it-closed", |beside| {
            super::super::seat::let_go(&beside.node.network, PANES, 7)
        }),
    ];
    for (ended, end) in ends {
        let beside = BesideAPane::new(&format!("notifier-tests-{ended}"));
        handle().block_on(async {
            let mut starting = std::pin::pin!(beside.starts());
            tokio::select! {
                _ = &mut starting => panic!("{ended}: the pane was not waited for"),
                _ = beside.the_pane_is_waited_for() => {}
            }
            assert_eq!(beside.views_read(), 0, "{ended}");
            end(&beside);
            starting.await;
        });
        assert_eq!(beside.views_read(), 1, "{ended}");
    }
}

#[test]
fn a_notifier_waits_for_no_pane_where_its_code_is_here_or_it_finds() {
    let waits_for_no_pane = |beside: &BesideAPane| {
        handle().block_on(async {
            tokio::select! {
                _ = beside.starts() => {}
                _ = beside.the_pane_is_waited_for() => panic!("it waited for a pane"),
            }
        });
        assert_eq!(beside.views_read(), 1);
    };
    let here = BesideAPane::new("notifier-tests-here");
    let views = vec![(here.listed[0].code, false)];
    handle().block_on(read_ahead(views, &here.node.asked_of));
    here.reads_the_list();
    lock(&here.pane).slot = Slot::Loading;
    waits_for_no_pane(&here);

    let finds = BesideAPane::new("notifier-tests-finder");
    let slotted = [(slot::ROLE, finds.listed[0].name.as_str())];
    let roster = &finds.node.network.roster;
    roster.bind(Some(abi::Roles::from_iter(slotted)));
    waits_for_no_pane(&finds);
}

/// [`notifier_posting`], its first turn asking `requests`.
fn notifier_asking(name: &str, capabilities: &str, requests: Vec<wire::Request>) -> Vec<u8> {
    notifier_starting(name, capabilities, "", requests)
}

/// [`notifier_asking`], which runs `init` as it starts.
fn notifier_starting(
    name: &str,
    capabilities: &str,
    init: &str,
    requests: Vec<wire::Request>,
) -> Vec<u8> {
    let turn = |requests| {
        let turn = wire::notifier::Turn {
            requests,
            cancels: Vec::new(),
            busy: false,
        };
        let bytes = wire::encode(&turn);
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
    let manifests = format!(
        r#"(@custom "{}" "{}")
        (@custom "{}" "{}")"#,
        wire::manifest::MANIFEST_SECTION,
        manifest(&format!("{name} view"), "op,"),
        wire::manifest::NOTIFIER_MANIFEST_SECTION,
        manifest(name, capabilities)
    );
    wat::parse_str(format!(
        r#"(module
        {manifests}
        (memory (export "memory") 2)
        (global $n (mut i32) (i32.const 0))
        (data (i32.const 65536) "{first}")
        (data (i32.const 69632) "{then}")
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        (func (export "init") unreachable)
        (func (export "tick") (param i32 i32) (result i64) unreachable)
        (func (export "snapshot") (result i64) unreachable)
        (func (export "restore") (param i32 i32) (result i64) unreachable)
        (func (export "notify_init") {init})
        (func (export "notify_tick") (param i32 i32) (result i64) {tick}))"#
    ))
    .unwrap()
}

/// A program's code blob carrying `view` as its view section, as a
/// founding packs it: a core module of custom sections.
pub(in crate::runtime) fn blob_carrying(view: &[u8]) -> Vec<u8> {
    blob_of_section(crate::backend::views::VIEW_SECTION, view)
}

/// A program's code blob whose one section is `name`, holding `held`.
pub(in crate::runtime) fn blob_of_section(name: &str, held: &[u8]) -> Vec<u8> {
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
    let mut body = Vec::new();
    leb(&mut body, name.len());
    body.extend_from_slice(name.as_bytes());
    body.extend_from_slice(held);
    let mut blob = b"\0asm\x01\0\0\0\0".to_vec();
    leb(&mut blob, body.len());
    blob.extend_from_slice(&body);
    blob
}

pub(in crate::runtime) fn mention() -> Notification {
    Notification {
        title: "ada mentioned you".into(),
        body: "look".into(),
        tag: "#general".into(),
        link: String::new(),
        ..Default::default()
    }
}

/// `program` listed with `blob` as its code, as a roster read lists it.
pub(in crate::runtime) fn listed(program: &str, blob: &[u8]) -> Program {
    Program {
        name: program.into(),
        code: blob_id(blob),
        bare: false,
    }
}

/// `program`'s rows in the app's notification centre.
pub(super) fn rows(program: &str) -> Vec<std::sync::Arc<notify::Entry>> {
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
    let (program, word) = (program.to_owned(), word.to_owned());
    crate::backend::save_notices("fake-network#00000000", move |words| {
        words.clear();
        words.insert(program.clone(), word.clone());
    });
}

/// No pane of the program is open, nor ever was: its notifier, started by
/// the roster read, posts by its own entries (the view's trap if run), and
/// the centre holds one row for it under the notifier's own name, raised as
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

/// However many roster reads list the program (one each block), one
/// notifier runs for it: one post, not one per read. Other code listed
/// replaces it, and the program leaving the roster stops it.
#[test]
fn one_notifier_runs_per_program_until_its_code_moves() {
    let _serial = serial();
    let program = "notifier-tests-one";
    allow(program);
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
    let tag = format!("{program}/#general");
    let wait_for_raised = |count: usize| {
        crate::contract::testing::wait_for_banners(|asked| {
            asked.iter().filter(|banner| banner.tag == tag).count() == count
        });
    };
    let notifiers = Notifiers::default();
    notifiers.reconcile(&node.asked_of, &[listed(program, &first)]);
    wait_for_raised(1);
    let first_run = lock(&notifiers.running)[program].stop.clone();
    notifiers.start_over();
    // the reads that follow, one a block, find it running
    for _ in 0..2 {
        notifiers.reconcile(&node.asked_of, &[listed(program, &first)]);
        assert!(first_run.same_channel(&lock(&notifiers.running)[program].stop));
    }
    assert_eq!(rows(program)[0].count, 1, "one notifier, one post");
    assert_eq!(notifiers.running(), [program]);

    // a new deployment: the new code's notifier posts under the same tag
    notifiers.reconcile(&node.asked_of, &[listed(program, &next)]);
    wait_for_raised(2);
    assert_eq!(rows(program)[0].view, "One v2");
    assert_eq!(rows(program)[0].count, 2);
    assert!(*first_run.borrow(), "the old notifier stopped");
    assert!(!first_run.same_channel(&lock(&notifiers.running)[program].stop));
    assert_eq!(notifiers.running(), [program]);

    notifiers.reconcile(&node.asked_of, &[]);
    assert!(notifiers.running().is_empty());
}

/// The one that finds is on its way from the connect until its first turn. From then on it finds, or
/// nobody does, by whether that turn listens for what is typed.
#[test]
fn what_is_typed_is_still_looked_for_until_the_one_that_finds_listens_or_ran_without() {
    let _serial = serial();
    let after_its_first_turn = |program: &'static str, first_turn: Vec<wire::Request>| {
        allow(program);
        let notifier = notifier_asking("Finder", "notify,slot,", first_turn);
        let blob = blob_carrying(&notifier);
        let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
        let (network, chain) = (&node.network, node.asked_of.chain.as_str());
        let bound = abi::Roles::from_iter([(slot::ROLE, program)]);
        network.roster.bind(Some(bound));
        network.roster.list_for_test(listed(program, &blob));
        let session = super::super::props(true, "fake-network#00000000", "ab", Some(Some(2)), "");
        network.set_props(session);
        let mut moved = slot::follow_offers(chain);
        let is_to_come = || *network.finders_to_come().borrow() > 0;

        assert!(!is_to_come(), "nothing is connected");
        network.notifiers.reached();
        assert!(is_to_come(), "its programs are not read");
        let starting = (network.notifiers).starting(&node.asked_of, &[listed(program, &blob)]);
        assert!(is_to_come(), "its code is not read");
        handle().block_on(async {
            starting.expect("nothing to start").await;
            network.finder_settles().await;
            let found = slot::found(chain);
            network.notifiers.stop_all();
            while slot::found(chain).is_some() {
                moved.changed().await.unwrap();
            }
            found
        })
    };
    let listens = wire::Request {
        id: 2,
        kind: "slot.typed".into(),
        payload: wire::encode(&()),
    };
    let posts = || posting(&mention());
    let found = after_its_first_turn("notifier-tests-finds", vec![posts(), listens]);
    assert_eq!(found, Some(wire::methods::SlotFound::default()));
    let found = after_its_first_turn("notifier-tests-finds-nothing", vec![posts()]);
    assert_eq!(found, None);
}

/// The same code would end again at every read, so it is not started at each: it is tried again
/// where a view that failed is.
#[test]
fn a_notifier_that_trapped_starts_again_only_as_the_views_start_over() {
    let program = "notifier-tests-traps";
    allow(program);
    let traps = notifier_starting("Traps", "notify,", "unreachable", Vec::new());
    let blob = blob_carrying(&traps);
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
    let notifiers = &node.network.notifiers;
    let read = || {
        notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
        lock(&notifiers.running)[program].stop.clone()
    };
    let first = read();
    handle().block_on(first.closed());
    assert!(read().same_channel(&first), "held off");
    node.network.views_start_over();
    assert!(!read().same_channel(&first), "started again");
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

/// Every other program's code is held back here until the node goes, and the one in the `sidebar`
/// role is listed after them all.
#[test]
fn the_notifier_in_the_sidebar_role_waits_for_no_other() {
    let _serial = serial();
    let program = "notifier-tests-slotted";
    allow(program);
    let blob = blob_carrying(&notifier_posting("Slotted", "notify,", &mention()));
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
    let held_back = (0..20).map(|n| {
        let other = format!("notifier-tests-held-back-{n}");
        listed(&other, other.as_bytes())
    });
    let mut programs: Vec<Program> = held_back.collect();
    programs.push(listed(program, &blob));
    let roster = &node.network.roster;
    roster.lock().clone_from(&programs);
    let slotted = [(crate::runtime::slot::ROLE, program)];
    roster.bind(Some(abi::Roles::from_iter(slotted)));
    let notifiers = Notifiers::default();
    notifiers.reconcile(&node.asked_of, &programs);
    let tag = format!("{program}/#general");
    crate::contract::testing::wait_for_banners(|asked| {
        asked.iter().any(|banner| banner.tag == tag)
    });
}

#[test]
fn a_blocked_programs_notifier_runs_on() {
    let program = "notifier-tests-blocked";
    let blob = blob_carrying(&notifier_posting("Blocked", "notify,", &mention()));
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob.clone()]);
    say(program, "Block");
    let notifiers = Notifiers::default();
    notifiers.reconcile(&node.asked_of, &[listed(program, &blob)]);
    assert_eq!(notifiers.running(), [program]);
}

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
    ];
    let wanted = wanted(&listed);
    let mut names: Vec<&str> = wanted.keys().copied().collect();
    names.sort();
    assert_eq!(names, ["notifier-tests-program", "notifier-tests-view"]);
    assert_eq!(wanted["notifier-tests-view"], (listed[1].code, true));
    assert_eq!(wanted["notifier-tests-program"], (listed[0].code, false));
}

#[test]
fn a_notifier_that_opens_a_socket_starts() {
    let network = crate::runtime::Network::new();
    let connection = lock(&network.connection).clone();
    let bytes = notifier_posting("Sockets", "notify,socket,", &mention());
    let started = handle().block_on(NOTIFIER.seated(
        "notifier-tests-socket",
        &bytes.into(),
        &connection,
        Preparation::Ahead,
    ));
    assert!(started.is_ok(), "{:?}", started.err());
}

/// A notifier runs with no one in front of it: one declaring what a press
/// or a yes admits is refused before it starts, by its own manifest and never
/// by the view's beside it.
#[test]
fn a_notifier_declaring_what_needs_a_person_is_refused() {
    let network = crate::runtime::Network::new();
    let connection = lock(&network.connection).clone();
    for capability in ["link,", "op,", "clipboard,", "invite,"] {
        let bytes = notifier_posting("Pushy", &format!("notify,{capability}"), &mention());
        let refused = handle()
            .block_on(NOTIFIER.seated(
                "notifier-tests-pushy",
                &bytes.into(),
                &connection,
                Preparation::Ahead,
            ))
            .err()
            .unwrap_or_else(|| panic!("{capability} started"));
        assert!(refused.contains("no one in front of it"), "{refused}");
    }
    let bytes = notifier_posting("Quiet", "notify,store,", &mention());
    let quiet = handle().block_on(NOTIFIER.seated(
        "notifier-tests-quiet",
        &bytes.into(),
        &connection,
        Preparation::Ahead,
    ));
    let quiet = quiet.expect("starts beside a view that declares what needs a person");
    assert_eq!(quiet.listing.name, Phrase::as_is("Quiet"));
    assert!(quiet.entries == Entries::Notifier);
}

#[test]
fn a_notifier_whose_own_manifest_cannot_be_read_is_not_started() {
    let network = crate::runtime::Network::new();
    let connection = lock(&network.connection).clone();
    let broken = notifier_asking("Broken", "notify", Vec::new());
    let refused = handle()
        .block_on(NOTIFIER.seated(
            "notifier-tests-broken-in-view",
            &broken.into(),
            &connection,
            Preparation::Ahead,
        ))
        .err()
        .expect("an unreadable manifest started");
    assert!(refused.contains("manifest cannot be read"), "{refused}");
}

/// The tests that post into the app's centre, one at a time: the fake
/// chain's log there is the process's.
pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    lock(&SERIAL)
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
    use crate::backend::views::view_of;
    let view = vec![7; 2 << 20];
    let blob = blob_carrying(&view);
    let id = blob_id(&blob);
    let kept = kept_path(&id);
    let _ = std::fs::remove_file(&kept);
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![blob]);
    let client = node.asked_of.client.clone().unwrap();
    let (read, asked) =
        crate::allocations::watching(|| handle().block_on(view_of(&client, &id, false, || {})));
    let largest = asked.largest;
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

#[test]
fn a_new_key_on_the_session_starts_the_notifier_again_under_it() {
    use futures::StreamExt as _;
    let _serial = serial();
    let program = "notifier-tests-rekey";
    allow(program);
    let posting = wire::Request {
        id: 1,
        kind: "notify.post".into(),
        payload: wire::encode(&mention()),
    };
    let keeping = wire::Request {
        id: 2,
        kind: "store.set".into(),
        payload: wire::encode(&("notified".to_owned(), Some(b"7".to_vec()))),
    };
    let code = notifier_asking("Rekey", "notify,store,", vec![posting, keeping]);
    let node = FakeNode::new(Vec::new(), Vec::new(), Vec::new());
    let session =
        |key: &str| super::super::props(true, "fake-network#00000000", key, Some(Some(2)), "");
    node.network.set_props(session("ab"));
    let mut heard = node.network.intents();
    let store = crate::backend::dirs().config.join("store");
    let network = store.join("fake-network_2300000000");
    let kept = || {
        let file = network
            .join("accounts")
            .join("2")
            .join(format!("{program}.borsh"));
        let queue = network.join(format!("{program}.borsh"));
        let (tell, told) = std::sync::mpsc::channel();
        kernel::in_order(&queue.to_string_lossy(), move || tell.send(()).unwrap());
        told.recv().unwrap();
        file.exists()
    };
    let moved = async {
        assert!(heard.next().await.is_some());
        assert!(kept());
        node.network.set_props(session("cd"));
        let (posted, intent) = heard.next().await.unwrap();
        assert_eq!(posted, program);
        assert!(
            matches!(intent, Intent::Notified),
            "a fresh instance's first turn"
        );
        assert!(kept(), "the fresh instance keeps its account's store");
    };
    let (props, key) = (node.network.props.subscribe(), node.network.key.subscribe());
    handle().block_on(async {
        let notifier = NOTIFIER
            .seated(program, &code.into(), &node.asked_of, Preparation::Ahead)
            .await
            .unwrap();
        tokio::select! {
            () = NOTIFIER.drive(notifier, props, key, None) => panic!("the notifier ended"),
            () = moved => {}
        }
    });
    let under_the_new_key = network.join("cd").join(format!("{program}.borsh"));
    assert!(
        !under_the_new_key.exists(),
        "nothing is kept under the new key"
    );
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
