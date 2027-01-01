use super::super::faces::Face;
use super::super::roster::{list_kept, read_roster};
use super::awaited::Awaited;
use super::*;
use crate::locale::Tongue;

/// The table on [`Mounted::reload_due`], row by row.
#[test]
fn a_roster_read_reloads_by_code_node_and_hold_off() {
    let code = [1; 32];
    let held = |code| Some(Retry { code });
    // (retry, same_code, asked_of_this_node) -> load
    let table = [
        (None, false, false, true),
        (None, true, false, true),
        (None, false, true, true),
        (None, true, true, false),
        // this very code waits, whatever else moved
        (held(Some(code)), false, false, false),
        (held(Some(code)), true, true, false),
        // held for another code, or for none: nothing held off here
        (held(Some([2; 32])), true, true, true),
        (held(None), true, true, true),
    ];
    for (nth, (retry, same_code, asked_of_this_node, load)) in table.into_iter().enumerate() {
        let seat = Mounted::seat();
        seat.lock().unwrap().retry = retry;
        assert_eq!(
            seat.lock()
                .unwrap()
                .reload_due(same_code, asked_of_this_node, Some(code)),
            load,
            "row {nth}"
        );
    }
}

/// Claim: a seat's code is being read while its bytes come, waits once they
/// are all here (shown or not) and is prepared while a loader compiles it,
/// and is settled once drawn, compiled, none or failed; new code the network
/// named over a settled seat goes the same way, never back, the view held
/// staying up, until its load lands; a load that moved on since leaves it
/// settled.
#[test]
fn a_seat_is_prepared_by_its_stage_and_by_new_code_on_its_way() {
    let network = crate::runtime::Network::new();
    let seat = Mounted::seat();
    let mut locked = seat.lock().unwrap();
    let mut prep = |slot| {
        locked.slot = slot;
        locked.prep()
    };
    let fetching = |received, total| Slot::Fetching { received, total };
    assert_eq!(prep(Slot::Loading), Prep::Reading);
    assert_eq!(prep(fetching(1, Some(2))), Prep::Reading);
    assert_eq!(prep(fetching(2, Some(2))), Prep::Waiting);
    assert_eq!(prep(Slot::Listed), Prep::Waiting);
    assert_eq!(prep(Slot::Compiling), Prep::Working);
    let compiled = || Slot::Compiled(ViewCode::for_test("Held", "", 320));
    for slot in [
        compiled(),
        Slot::Empty,
        Slot::Failed(Failure::Refused(words::own("x"))),
    ] {
        assert_eq!(prep(slot), Prep::Settled);
    }
    locked.slot = compiled();
    let generation = locked.start();
    locked.replacing = Some((generation, Prep::Reading));
    assert_eq!(locked.prep(), Prep::Reading, "new code coming");
    for (stage, prep) in [
        (fetching(2, Some(2)), Prep::Waiting),
        (fetching(0, None), Prep::Waiting),
        (Slot::Compiling, Prep::Working),
    ] {
        locked.show(generation, stage);
        assert_eq!(locked.prep(), prep, "the new code's stage");
    }
    assert!(
        matches!(locked.slot, Slot::Compiled(_)),
        "the view held went"
    );
    let asked_of = network.connection.lock().unwrap().clone();
    let mut timing = LoadTiming::default();
    let loaded = Ok(Loaded::Empty);
    install(
        "seat-tests-prep",
        &mut locked,
        generation,
        &asked_of,
        None,
        loaded,
        &mut timing,
    );
    assert_eq!(locked.prep(), Prep::Settled, "landed and still preparing");
    locked.slot = compiled();
    let generation = locked.start();
    locked.replacing = Some((generation, Prep::Working));
    locked.start();
    assert_eq!(locked.prep(), Prep::Settled, "a load that moved on");
}

/// Claim: a load's stage never steps back (its loader reading again the
/// bytes the read ahead read leaves it listed), and a load that starts over
/// begins at `Loading`, none of the last one's stages its own.
#[test]
fn a_loads_stage_never_steps_back_and_a_new_load_starts_over() {
    let seat = Mounted::seat();
    let mut locked = seat.lock().unwrap();
    let generation = locked.start();
    locked.show(generation, Slot::Listed);
    let fetching = Slot::Fetching {
        received: 0,
        total: None,
    };
    locked.show(generation, fetching);
    assert!(
        matches!(locked.slot, Slot::Listed),
        "the stage stepped back"
    );
    locked.show(generation, Slot::Compiling);
    assert!(matches!(locked.slot, Slot::Compiling));
    locked.start();
    assert!(
        matches!(locked.slot, Slot::Loading),
        "the new load began where the last one was"
    );
}

/// Claim: a load a pane claimed while it waited (a tap on a tile still
/// waiting) goes ahead of the preloads queued before it.
#[test]
fn a_load_a_pane_claimed_goes_first() {
    let network = crate::runtime::Network::new();
    let load = |instance| {
        let seat = Mounted::seat();
        lock(&seat).instance = instance;
        Load {
            program: "seat-tests-next",
            seat,
            generation: 1,
            asked_of: network.connection.lock().unwrap().clone(),
            code: None,
        }
    };
    let mut loaders = Loaders {
        waiting: VecDeque::from([load(0), load(0), load(3), load(0)]),
        running: 0,
        one_runs_for_no_pane: false,
        awaited: Vec::new(),
    };
    assert_eq!(loaders.next(), Some((2, false)));
    loaders.one_runs_for_no_pane = true;
    assert_eq!(loaders.next(), Some((2, false)));
    loaders.waiting = VecDeque::from([load(0), load(0)]);
    assert_eq!(loaders.next(), None);
    loaders.one_runs_for_no_pane = false;
    assert_eq!(loaders.next(), Some((0, true)));
    loaders.waiting.clear();
    assert_eq!(loaders.next(), None);
}

/// On a phone all views share one page and a few cores: those of twenty programs nobody opened, made while the task a
/// link opened still read, kept its conversation off the screen for about 0.4 s longer (task 3602).
#[test]
fn a_load_for_no_pane_waits_until_every_pane_looked_at_has_come() {
    let view = view_declaring("Ahead", "", Tint::None, "");
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![view.clone()]);
    let load = |instance| {
        let seat = Mounted::seat();
        lock(&seat).instance = instance;
        let generation = lock(&seat).start();
        queue(Load {
            program: "seat-tests-ahead",
            seat: seat.clone(),
            generation,
            asked_of: node.asked_of.clone(),
            code: Some((blob_id(&view), true)),
        });
        seat
    };
    let looked_at = [Awaited::on(&node.network), Awaited::on(&node.network)];
    let ahead = load(0);
    let opened = load(7);
    wait_for_seat(&opened, |seat| !seat.slot.loading());
    let [one, other] = looked_at;
    drop(one);
    let waits = (lock(&LOADING).waiting.iter()).any(|load| Arc::ptr_eq(&load.seat, &ahead));
    assert!(waits, "the other is looked at still");
    drop(other);
    wait_for_seat(&ahead, |seat| !seat.slot.loading());
}

#[test]
fn a_seat_a_pane_holds_is_shown_while_another_read_of_the_roster_hangs() {
    const PROGRAM: &str = "seat-tests-held-in-a-roster-read";
    let view = view_declaring("Held", "", Tint::None, "");
    let hangs = ::programs::View {
        name: "seat-tests-hangs-first".into(),
        view: unserved(),
    };
    let held_view = ::programs::View {
        name: PROGRAM.into(),
        view: blob_id(&view),
    };
    let node = FakeNode::new(Vec::new(), vec![hangs, held_view], vec![view]);
    let (roster, registry) = (Roster::default(), Registry::default());
    let seat = Mounted::seat();
    lock(&seat).instance = 7501;
    lock(&registry).insert((PROGRAM, 7501), seat.clone());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    node.wait_for_held(|held| held == 1);
    wait_for_seat(&seat, |seat| !seat.slot.loading());
    assert_eq!(node.held().0, 1, "the other read stopped hanging");
}

/// Claim: a roster read reads every preload's bytes before any is prepared,
/// a view's kept as its manifest and the bytes let go; until the last is
/// read none is shown (each counts as read, still on its way), and then all
/// are, at once under the registry's lock the rail reads under: one listed
/// and prepared, one with no view none, and one whose bytes did not come
/// failed, holding none of the others. (That the loader's second read is
/// off the disk is not seen here: a test thread's files are its own, and
/// the read ahead runs on the runtime's threads.)
#[test]
fn a_roster_read_reads_every_program_before_it_prepares_any() {
    let view = view_declaring("Alpha", "", Tint::None, "");
    let code = blob_id(&view);
    let listed_view = ::programs::View {
        name: "ahead-view".into(),
        view: code,
    };
    let viewless = b"\0asm\x01\0\0\0".to_vec();
    let none = ::programs::Entry {
        program: "ahead-none".into(),
        code: blob_id(&viewless),
        params: Vec::new(),
    };
    let withheld = ::programs::View {
        name: "ahead-withheld".into(),
        view: unserved(),
    };
    let node = FakeNode::new(
        vec![none],
        vec![listed_view, withheld],
        vec![view, viewless],
    );
    let network = node.network.clone();
    let read = read_roster(node.asked_of.clone(), &network.roster, &network.seats);
    handle().block_on(read);
    let seat = |program| lock(&network.seats)[&(program, 0)].clone();
    let (view, none, held) = (
        seat("ahead-view"),
        seat("ahead-none"),
        seat("ahead-withheld"),
    );
    for seat in [&view, &none] {
        wait_for_seat(seat, |seat| seat.prep() != Prep::Reading);
        assert_eq!(lock(seat).prep(), Prep::Waiting, "{}", landed(&lock(seat)));
    }
    node.wait_for_held(|held| held == 1);
    assert!(
        matches!(lock(&view).slot, Slot::Fetching { .. } | Slot::Read),
        "shown or prepared before every program was read"
    );
    assert!(
        matches!(lock(&none).slot, Slot::Read),
        "landed before every program was read"
    );
    assert_eq!(lock(&held).prep(), Prep::Reading);
    // the node lets the third go unanswered, under the rail's lock
    let answers = node.held.clone();
    let changed = node.changed.clone();
    let rail = lock(&network.seats);
    drop(node);
    drop(
        changed
            .wait_while(answers.lock().unwrap(), |held| held.now != 0)
            .unwrap(),
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        matches!(lock(&view).slot, Slot::Fetching { .. } | Slot::Read),
        "shown while the rail's lock was held"
    );
    drop(rail);
    for seat in [&view, &none, &held] {
        wait_for_seat(seat, |seat| !seat.slot.loading());
    }
    assert!(
        matches!(&lock(&view).slot, Slot::Compiled(code) if code.listing.name.english() == "Alpha")
    );
    assert!(matches!(lock(&none).slot, Slot::Empty));
    assert!(matches!(lock(&held).slot, Slot::Failed(..)));
}

/// Claim: a pane that claims a seat whose preload is still in a read ahead
/// (a link opened at a cold start) loads it itself at once, while another
/// read of the batch hangs; the batch's load of it is let go when it flips.
#[test]
fn a_seat_claimed_mid_read_is_loaded_while_another_read_hangs() {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "seat-tests-claimed-mid-read";
    let view = view_declaring("Claimed", "", Tint::None, "");
    let code = blob_id(&view);
    let listed_view = ::programs::View {
        name: PROGRAM.into(),
        view: code,
    };
    let hangs = ::programs::View {
        name: "seat-tests-hangs".into(),
        view: unserved(),
    };
    let node = FakeNode::new(Vec::new(), vec![listed_view, hangs], vec![view]);
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    let seat = lock(&registry)[&(PROGRAM, 0)].clone();
    wait_for_seat(&seat, |seat| seat.prep() != Prep::Reading);
    assert_eq!(
        lock(&seat).prep(),
        Prep::Waiting,
        "{}",
        landed(&lock(&seat))
    );
    node.wait_for_held(|held| held == 1);
    network
        .roster
        .list_for_test(crate::backend::views::Program {
            name: PROGRAM.into(),
            code,
            bare: true,
        });
    lock(&network.seats).insert((PROGRAM, 0), seat);
    let opened = mounted(&network, PROGRAM, 7401);
    // with no node in a test, the pane's own load fails, offering Retry
    wait_for_seat(&opened, |seat| matches!(seat.slot, Slot::Failed(..)));
    lock(&network.seats).remove(&(PROGRAM, 7401));
    network
        .roster
        .lock()
        .retain(|program| program.name != PROGRAM);
    assert_eq!(node.held().0, 1, "the other read stopped hanging");
}

/// Claim: a read that panics is that program's failure, as a loader's
/// panic is, and the read ahead flips with every other program shown.
#[test]
fn a_read_that_panics_lands_failed_and_the_batch_flips() {
    let view = view_declaring("Beside", "", Tint::None, "");
    let code = blob_id(&view);
    let listed_view = ::programs::View {
        name: "seat-tests-beside-a-panic".into(),
        view: code,
    };
    let node = FakeNode::new(
        vec![listed(PANICS_READING, "panics")],
        vec![listed_view],
        vec![view],
    );
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    let seat = |program| lock(&registry)[&(program, 0)].clone();
    let (panics, beside) = (seat(PANICS_READING), seat("seat-tests-beside-a-panic"));
    for seat in [&panics, &beside] {
        wait_for_seat(seat, |seat| !seat.slot.loading());
    }
    assert!(
        matches!(&lock(&panics).slot, Slot::Failed(failure) if failure.to_string().contains("stopped reading")),
        "the panic not its failure"
    );
    assert!(
        matches!(&lock(&beside).slot, Slot::Compiled(code) if code.listing.name.english() == "Beside")
    );
}

/// Claim: a roster read that finds a program moved to new code over a view
/// the seat holds counts it as being prepared while the new code comes, the
/// view held staying up; one that asks the same code again of a new node
/// does not: nothing new is coming.
#[test]
fn new_code_over_a_held_view_counts_as_being_prepared() {
    let (moved, same) = ("seat-tests-moved", "seat-tests-same");
    let node = FakeNode::new(
        vec![listed(moved, "moved-new"), listed(same, "same")],
        Vec::new(),
        Vec::new(),
    );
    let (roster, registry) = (Roster::default(), Registry::default());
    let held = |name: &str, seed: &str| crate::backend::views::Program {
        name: name.into(),
        code: blob_id(seed.as_bytes()),
        bare: false,
    };
    roster
        .lock()
        .extend([held(moved, "moved-old"), held(same, "same")]);
    let seat = |program| {
        let seat = Mounted::seat();
        {
            let mut locked = seat.lock().unwrap();
            locked.slot = Slot::Compiled(ViewCode::for_test("Held", "", 320));
            locked.generation = 1;
            // compiled off another node: both are asked again
            locked.rev = node.asked_of.rev.wrapping_add(1);
        }
        lock(&registry).insert((intern(program), 0), seat.clone());
        seat
    };
    let (moved_seat, same_seat) = (seat(moved), seat(same));
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert_ne!(
        lock(&moved_seat).prep(),
        Prep::Settled,
        "new code not counted"
    );
    assert_eq!(
        lock(&same_seat).prep(),
        Prep::Settled,
        "the same code counted"
    );
    node.wait_for_held(|held| held == 1);
    assert_eq!(lock(&moved_seat).prep(), Prep::Reading);
    assert!(
        matches!(lock(&moved_seat).slot, Slot::Compiled(_)),
        "the view held went"
    );
    assert_eq!(lock(&same_seat).prep(), Prep::Settled);
}

#[test]
fn why_a_view_is_not_there_is_said_in_both_languages() {
    use crate::backend::blobs::Fetch;
    let silent = Phrase::as_is("it did not answer");
    let fetched = [
        (Fetch::Unreachable(silent), "연결되면 자동으로 열립니다."),
        (Fetch::NotHeld, "잠시 뒤 다시 시도하세요."),
    ];
    for (fetch, korean) in fetched {
        let standin = standin::Standin::from(&Failure::of(fetch));
        assert_eq!(standin.words.said(Tongue::brought("ko")), korean);
    }
}

/// Its bytes come in their hundreds, and what stands moves by the percent alone.
#[test]
fn a_download_moves_what_stands_once_a_percent() {
    use standin::Step;
    let on_its_way = |received, total| standin::Standin::from(&Slot::Fetching { received, total });
    let of_four_million = |received| on_its_way(received, Some(4_000_000));
    assert_eq!(of_four_million(12_000), of_four_million(30_000));
    let step = |standin: standin::Standin| standin.loading;
    assert_eq!(step(on_its_way(0, None)), Some(Step::Downloading(None)));
    let most_of_it = step(of_four_million(3_000_000));
    assert_eq!(most_of_it, Some(Step::Downloading(Some(75))));
    assert_eq!(step(of_four_million(4_000_000)), Some(Step::Opening));
}

/// A view that fails to load is held off under the blob the roster names,
/// not under its own section's hash: the two never match, and keying on
/// the section had every block reload the failed view.
#[test]
fn a_failed_view_is_held_off_under_the_code_the_roster_names() {
    let code = [1; 32];
    let section = [9; 32];
    let seat = Mounted::seat();
    let mut locked = seat.lock().unwrap();
    locked.load_failed(
        "seat-tests-failed",
        Some(code),
        Unloaded {
            hash: Some(section),
            failure: Failure::Refused(words::own("not a view")),
        },
    );
    assert!(matches!(locked.slot, Slot::Failed(..)));
    assert!(
        !locked.reload_due(true, true, Some(code)),
        "held off: the same code is not asked again"
    );
    assert!(
        locked.reload_due(true, true, Some([2; 32])),
        "another code is not held off"
    );

    // a failure before any candidate holds nothing off
    locked.load_failed(
        "seat-tests-failed",
        Some(code),
        Unloaded {
            hash: None,
            failure: Failure::Unreachable(words::own("no node")),
        },
    );
    assert_eq!(locked.retry.as_ref().unwrap().code, None);
    assert!(locked.reload_due(true, true, Some(code)));
}

/// The start a load parked on `seat`, once it is there, run as the
/// window thread runs it (`start_in`): at once, on the wasmtime runner.
fn start_parked(seat: &Arc<Mutex<Mounted>>, program: &'static str) {
    wait_for_seat(seat, |seat| {
        seat.to_start.is_some() || matches!(seat.slot, Slot::Failed(..) | Slot::Empty)
    });
    assert!(lock(seat).to_start.is_some(), "no start was parked");
    futures::executor::block_on(start_in(seat.clone(), program));
}

fn landed(seat: &Mounted) -> String {
    match &seat.slot {
        Slot::Loading => "loading".into(),
        Slot::Fetching { received, total } => format!("fetching {received} of {total:?}"),
        Slot::Read => "read".into(),
        Slot::Faced => "faced".into(),
        Slot::Listed => "listed".into(),
        Slot::Compiling => "compiling".into(),
        Slot::Compiled(code) => format!("compiled {}", code.listing.name.english()),
        Slot::Ready(_) => "ready".into(),
        Slot::Empty => "empty".into(),
        Slot::Failed(failure) => format!("failed: {failure}"),
    }
}

pub(in crate::runtime) fn wait_for_seat(
    seat: &Arc<Mutex<Mounted>>,
    done: impl Fn(&Mounted) -> bool,
) {
    let mut changed = lock(seat).wake.subscribe();
    futures::executor::block_on(async {
        loop {
            changed.borrow_and_update();
            if done(&lock(seat)) {
                break;
            }
            changed.changed().await.expect("the seat changed");
        }
    });
}

/// A node on a local socket: it answers the programs role's two roster
/// questions with `programs` and `views`, the roles question with `roles`
/// (counted), and a blob among `blobs` (bodies) with its bytes. Any other blob it holds —
/// the request read, no answer — until it is dropped, counting the blobs it
/// holds at once and the most it ever did.
pub(in crate::runtime) struct FakeNode {
    pub(in crate::runtime) asked_of: Connection,
    pub(in crate::runtime) network: Arc<crate::runtime::Network>,
    held: Arc<Mutex<Held>>,
    changed: Arc<std::sync::Condvar>,
}

#[derive(Default)]
struct Held {
    now: usize,
    most: usize,
    asked: usize,
    let_go: usize,
    blob_requests: usize,
    ranges_asked: Vec<(abi::BlobId, u64, u64)>,
    ranges_cut_off: bool,
    sizes_asked: Vec<abi::BlobId>,
    blobs_asked: Vec<Vec<abi::BlobId>>,
    released: bool,
    roles_asked: usize,
    scheduled_asked: usize,
    sections_asked: usize,
    /// Whether it answers the list and the roles only once it was asked for both, and how many of the two it was.
    answers_together: bool,
    asked_together: usize,
    renames_asked: usize,
    renames_failing: usize,
    renames_unknown: bool,
    programs_at: Option<String>,
    lists_now: Option<Vec<::programs::Entry>>,
}

/// What a fake node answers.
struct Answers {
    /// The network its status names.
    network: String,
    programs: Vec<::programs::Entry>,
    views: Vec<::programs::View>,
    roles: RolesAnswer,
    blobs: Vec<(abi::BlobId, Vec<u8>)>,
}

enum RolesAnswer {
    Filled(Vec<::programs::Filled>),
    /// From before `Filled` was asked.
    Older(abi::Roles),
    Refused,
    Unreadable,
}

fn filled(role: &str, program: &str, office: bool) -> ::programs::Filled {
    ::programs::Filled {
        role: role.into(),
        program: program.into(),
        office,
    }
}

fn offices() -> RolesAnswer {
    let every = roles();
    let every = every.iter();
    RolesAnswer::Filled((every.map(|(role, program)| filled(role, program, true))).collect())
}

impl FakeNode {
    pub(in crate::runtime) fn new(
        programs: Vec<::programs::Entry>,
        views: Vec<::programs::View>,
        blobs: Vec<Vec<u8>>,
    ) -> Self {
        Self::with_roles(programs, views, offices(), blobs)
    }

    fn with_roles(
        programs: Vec<::programs::Entry>,
        views: Vec<::programs::View>,
        roles: RolesAnswer,
        blobs: Vec<Vec<u8>>,
    ) -> Self {
        Self::serving("fake-network", programs, views, roles, blobs)
    }

    fn serving(
        network: &str,
        programs: Vec<::programs::Entry>,
        views: Vec<::programs::View>,
        roles: RolesAnswer,
        blobs: Vec<Vec<u8>>,
    ) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let answers = Arc::new(Answers {
            network: network.into(),
            programs,
            views,
            roles,
            blobs: blobs
                .into_iter()
                .map(|body| (blob_id(&body), framed(&body)))
                .collect(),
        });
        let held = Arc::new(Mutex::new(Held::default()));
        let changed = Arc::new(std::sync::Condvar::new());
        let holding = held.clone();
        let changes = changed.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (answers, held) = (answers.clone(), holding.clone());
                let changed = changes.clone();
                std::thread::spawn(move || answer(stream, &answers, &held, &changed));
            }
        });
        let own = network_at(address, network);
        let asked_of = lock(&own.connection).clone();
        FakeNode {
            asked_of,
            network: own,
            held,
            changed,
        }
    }

    pub(in crate::runtime) fn held(&self) -> (usize, usize) {
        let held = self.held.lock().unwrap();
        (held.now, held.most)
    }

    pub(in crate::runtime) fn by_section(mut self) -> Self {
        let client = self.asked_of.client.clone().unwrap();
        let components =
            crate::backend::views::Components::new(client, &self.asked_of.chain, false);
        self.asked_of.components = Some(Arc::new(components));
        lock(&self.network.connection).components = self.asked_of.components.clone();
        self
    }

    pub(in crate::runtime) fn lengths_read_of(&self, code: &abi::BlobId) -> Vec<u64> {
        let held = self.held.lock().unwrap();
        let ranges = held.ranges_asked.iter();
        ranges
            .filter(|(asked, ..)| asked == code)
            .map(|(_, _, len)| *len)
            .collect()
    }

    pub(in crate::runtime) fn sizes_asked(&self) -> Vec<abi::BlobId> {
        self.held.lock().unwrap().sizes_asked.clone()
    }

    /// Whether the connection an answer to ranges comes over breaks before any of them came.
    pub(in crate::runtime) fn cuts_ranges_off(&self, cut_off: bool) {
        self.held.lock().unwrap().ranges_cut_off = cut_off;
    }

    /// The programs it lists from now on, as after a change to them.
    fn lists(&self, programs: Vec<::programs::Entry>) {
        self.held.lock().unwrap().lists_now = Some(programs);
    }

    pub(in crate::runtime) fn wait_for_held(&self, done: impl Fn(usize) -> bool) {
        drop(
            self.changed
                .wait_while(self.held.lock().unwrap(), |held| !done(held.now))
                .unwrap(),
        );
    }

    fn wait_until(&self, done: impl Fn(&Held) -> bool) {
        drop(
            self.changed
                .wait_while(self.held.lock().unwrap(), |held| !done(held))
                .unwrap(),
        );
    }

    pub(in crate::runtime) fn wait_for_schedule_asks(&self, asks: usize) {
        self.wait_until(|held| held.scheduled_asked >= asks);
    }

    pub(in crate::runtime) fn let_one_go(&self) {
        self.held.lock().unwrap().let_go += 1;
        self.changed.notify_all();
    }
}

impl Drop for FakeNode {
    fn drop(&mut self) {
        self.held.lock().unwrap().released = true;
        self.changed.notify_all();
    }
}

fn answer(
    mut stream: std::net::TcpStream,
    answers: &Answers,
    held: &Mutex<Held>,
    changed: &std::sync::Condvar,
) {
    use super::super::kernel::tests::{read_request, respond};
    let (line, body) = read_request(&mut stream);
    if line.starts_with("GET /v1/status ") {
        let programs_at = held.lock().unwrap().programs_at.clone();
        let roles = match programs_at {
            Some(programs) => abi::Roles::from_iter([
                (abi::role::PROGRAMS, programs.as_str()),
                (abi::role::VALIDATORS, "valset"),
                (abi::role::IDENTITY, "identity"),
            ]),
            None => crate::backend::test_roles(),
        };
        let status = noded_client::wire::Status {
            network: answers.network.clone(),
            roles,
            ..status(0)
        };
        return respond(&mut stream, "200 OK", &abi::encode(&status));
    }
    if line.starts_with("POST /v1/query ") {
        let query: noded_client::wire::Query = abi::decode(&body).unwrap();
        let noded_client::wire::Ask::Signed(frame) = query.ask else {
            panic!("an unsigned query");
        };
        let frame: noded_client::wire::Frame = abi::decode(&frame).unwrap();
        let programs_at = held.lock().unwrap().programs_at.clone();
        let elsewhere = programs_at.is_some_and(|programs| programs != frame.body.target);
        if elsewhere {
            let refused = abi::Refusal::new(abi::reason::UNKNOWN_PROGRAM, frame.body.target);
            return respond(&mut stream, "400 Bad Request", &abi::encode(&refused));
        }
        let lists_now = held.lock().unwrap().lists_now.clone();
        let programs = lists_now.unwrap_or_else(|| answers.programs.clone());
        let query: ::programs::Query = abi::decode(&frame.body.payload).unwrap();
        if matches!(query, ::programs::Query::Roster | ::programs::Query::Filled) {
            answers_together(held, changed);
        }
        let reply = match query {
            ::programs::Query::Roster => ::programs::Reply::Roster {
                height: 1,
                programs,
                views: answers.views.clone(),
            },
            ::programs::Query::Sections { .. } => {
                held.lock().unwrap().sections_asked += 1;
                ::programs::Reply::Sections(::programs::PageResponse {
                    height: 1,
                    next: None,
                    items: programs
                        .iter()
                        .map(|entry| {
                            let layout = answers
                                .blobs
                                .iter()
                                .find(|(id, _)| *id == entry.code)
                                .map(|(_, framed)| section_layout(framed))
                                .unwrap_or(::programs::SectionLayout::Unread("not held".into()));
                            ::programs::Sectioned {
                                program: entry.program.clone(),
                                code: entry.code,
                                layout,
                            }
                        })
                        .collect(),
                })
            }
            ::programs::Query::Filled => {
                held.lock().unwrap().roles_asked += 1;
                match &answers.roles {
                    RolesAnswer::Filled(filled) => ::programs::Reply::Filled(filled.clone()),
                    RolesAnswer::Older(_) | RolesAnswer::Refused => return unknown(&mut stream),
                    RolesAnswer::Unreadable => {
                        let newer = [abi::encode(&::programs::Reply::Roles(roles())), vec![1]];
                        return respond(&mut stream, "200 OK", &abi::encode(&newer.concat()));
                    }
                }
            }
            ::programs::Query::Roles => match &answers.roles {
                RolesAnswer::Older(roles) => ::programs::Reply::Roles(roles.clone()),
                _ => return unknown(&mut stream),
            },
            ::programs::Query::Renames(_) => {
                let mut asked = held.lock().unwrap();
                asked.renames_asked += 1;
                let is_unknown = asked.renames_unknown;
                let failing = asked.renames_failing > 0;
                asked.renames_failing = asked.renames_failing.saturating_sub(1);
                drop(asked);
                if is_unknown {
                    return unknown(&mut stream);
                }
                if failing {
                    return respond(&mut stream, "503 Service Unavailable", b"catching up");
                }
                renames_of(answers)
            }
            ::programs::Query::Scheduled { .. } => {
                held.lock().unwrap().scheduled_asked += 1;
                changed.notify_all();
                ::programs::Reply::Scheduled(::programs::PageResponse {
                    height: 1,
                    items: Vec::new(),
                    next: None,
                })
            }
            other => panic!("unexpected programs query: {other:?}"),
        };
        return respond(&mut stream, "200 OK", &abi::encode(&abi::encode(&reply)));
    }
    if line.starts_with("GET /v1/capabilities ") {
        let served = vec![noded_client::capabilities::BLOBS_SIZES.to_owned()];
        return respond(&mut stream, "200 OK", &abi::encode(&served));
    }
    if line.starts_with("POST /v1/blobs/sizes ") {
        use noded_client::wire::Served;
        let asked: Vec<abi::BlobId> = abi::decode(&body).unwrap();
        held.lock().unwrap().sizes_asked.extend_from_slice(&asked);
        let size = |id: &abi::BlobId| {
            let (_, framed) = answers.blobs.iter().find(|(blob, _)| blob == id)?;
            let start = framed.iter().position(|byte| *byte == 0).unwrap() + 1;
            Some(Served::Held(abi::encode(&((framed.len() - start) as u64))))
        };
        let sizes = asked.iter().map(|id| size(id).unwrap_or(Served::Absent));
        let sizes: Vec<Served> = sizes.collect();
        return respond(&mut stream, "200 OK", &abi::encode(&sizes));
    }
    if line.starts_with("POST /v1/blobs/ranges ") {
        let ranges: Vec<(abi::BlobId, u64, u64)> = abi::decode(&body).unwrap();
        let cut_off = {
            let mut held = held.lock().unwrap();
            held.ranges_asked.extend_from_slice(&ranges);
            held.ranges_cut_off
        };
        if cut_off {
            use std::io::Write as _;
            let head = "HTTP/1.1 200 OK\r\nContent-Length: 1024\r\n\r\n";
            return stream.write_all(head.as_bytes()).unwrap();
        }
        let mut reply = (ranges.len() as u32).to_le_bytes().to_vec();
        for (code, offset, len) in ranges {
            match answers.blobs.iter().find(|(id, _)| *id == code) {
                Some((_, framed)) => {
                    let start = framed.iter().position(|byte| *byte == 0).unwrap() + 1;
                    reply.push(1);
                    reply.extend_from_slice(
                        &framed[start + offset as usize..start + (offset + len) as usize],
                    );
                }
                None => reply.push(0),
            }
        }
        return respond(&mut stream, "200 OK", &reply);
    }
    if line.starts_with("POST /v1/blobs ") {
        return stream_blobs(stream, &body, answers, held, changed);
    }
    let asked: abi::BlobId = abi::decode(&body).unwrap();
    if let Some((_, framed)) = answers.blobs.iter().find(|(id, _)| *id == asked) {
        return respond(&mut stream, "200 OK", &abi::encode(&Some(framed.clone())));
    }
    hold_blob(held, changed);
    respond(&mut stream, "404 Not Found", b"gone");
    held.lock().unwrap().now -= 1;
    changed.notify_all();
}

fn section_layout(framed: &[u8]) -> ::programs::SectionLayout {
    let start = framed.iter().position(|byte| *byte == 0).unwrap() + 1;
    let body = &framed[start..];
    if !body.starts_with(b"\0asm\x01\0\0\0") {
        return ::programs::SectionLayout::NoModule;
    }
    let mut sections = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(body) {
        match payload {
            Ok(wasmparser::Payload::CustomSection(section)) => {
                sections.push(::programs::CodeSection {
                    name: section.name().into(),
                    offset: section.data_offset() as u64,
                    len: section.data().len() as u64,
                })
            }
            Ok(_) => {}
            Err(error) => return ::programs::SectionLayout::Unread(error.to_string()),
        }
    }
    ::programs::SectionLayout::Module(sections)
}

fn answers_together(held: &Mutex<Held>, changed: &std::sync::Condvar) {
    let mut asked = held.lock().unwrap();
    asked.asked_together += 1;
    changed.notify_all();
    let waits =
        |held: &mut Held| held.answers_together && held.asked_together < 2 && !held.released;
    drop(changed.wait_while(asked, waits).unwrap());
}

fn hold_blob(held: &Mutex<Held>, changed: &std::sync::Condvar) {
    {
        let mut held = held.lock().unwrap();
        held.now += 1;
        held.most = held.most.max(held.now);
        held.asked += 1;
    }
    changed.notify_all();
    let mut waiting = changed
        .wait_while(held.lock().unwrap(), |held| {
            !held.released && held.let_go == 0
        })
        .unwrap();
    if !waiting.released {
        waiting.let_go -= 1;
    }
}

fn stream_blobs(
    mut stream: std::net::TcpStream,
    body: &[u8],
    answers: &Answers,
    held: &Mutex<Held>,
    changed: &std::sync::Condvar,
) {
    use std::io::Write as _;
    let ids: Vec<abi::BlobId> = abi::decode(body).unwrap();
    {
        let mut held = held.lock().unwrap();
        held.blob_requests += 1;
        held.blobs_asked.push(ids.clone());
    }
    let head = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
    let count = (ids.len() as u32).to_le_bytes();
    let began = stream.write_all(head.as_bytes());
    if began.and_then(|()| stream.write_all(&count)).is_err() {
        return;
    }
    for id in ids {
        let item = match answers.blobs.iter().find(|(blob, _)| *blob == id) {
            Some((_, framed)) => abi::encode(&Some(framed.clone())),
            None => {
                hold_blob(held, changed);
                held.lock().unwrap().now -= 1;
                changed.notify_all();
                abi::encode(&None::<Vec<u8>>)
            }
        };
        if stream
            .write_all(&item)
            .and_then(|()| stream.flush())
            .is_err()
        {
            return;
        }
    }
}

fn status(height: u64) -> noded_client::wire::Status {
    use noded_client::wire as noded;
    noded::Status {
        network: "fake-network".into(),
        time: 1,
        block_time_ms: 1_000,
        epoch_length: 100,
        height,
        tip: [0; 32],
        root: abi::Root([0; 32]),
        epoch: 0,
        identity: Vec::new(),
        contract: noded::NODE_CONTRACT,
        genesis: [0; 32],
        roles: crate::backend::test_roles(),
    }
}

struct ProgramsNode {
    asked_of: Connection,
    _network: Arc<crate::runtime::Network>,
    tip: Arc<std::sync::atomic::AtomicU64>,
    /// The tip it reaches as soon as it has answered with its list.
    tip_once_listed: Arc<Mutex<Option<u64>>>,
    running: abi::BlobId,
    scheduled: abi::BlobId,
}

impl ProgramsNode {
    fn swapping(program: &'static str, at: u64) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let tip = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let height = tip.clone();
        let tip_once_listed = Arc::<Mutex<Option<u64>>>::default();
        let reaches = tip_once_listed.clone();
        let (founded, codes) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (programs, running, scheduled) = programs_swapping(program, at);
            founded.send((running, scheduled)).unwrap();
            for mut stream in listener.incoming().flatten() {
                let tip = height.load(std::sync::atomic::Ordering::SeqCst);
                let listed = serve_programs(&mut stream, &programs, tip);
                let reached = listed.then(|| reaches.lock().unwrap().take()).flatten();
                if let Some(tip) = reached {
                    height.store(tip, std::sync::atomic::Ordering::SeqCst);
                }
            }
        });
        let (running, scheduled) = codes.recv().unwrap();
        let network = network_at(address, "fake-network");
        let asked_of = lock(&network.connection).clone();
        ProgramsNode {
            asked_of,
            _network: network,
            tip,
            tip_once_listed,
            running,
            scheduled,
        }
    }

    fn code_at(
        &self,
        tip: u64,
        program: &str,
        roster: &Roster,
        registry: &Registry,
    ) -> Option<abi::BlobId> {
        self.tip.store(tip, std::sync::atomic::Ordering::SeqCst);
        handle().block_on(read_roster(self.asked_of.clone(), roster, registry));
        let listed = roster.lock();
        listed
            .iter()
            .find(|entry| entry.name == program)
            .map(|entry| entry.code)
    }
}

fn programs_env(height: u64, origin: ::program::Origin) -> ::program::Env {
    ::program::Env {
        height,
        origin,
        sender: None,
        ..::program::MockHost::env(programs_program::PROGRAM)
    }
}

/// The programs program with one change of `program` scheduled at `at`, beside validators that voted no protocol
/// version, where a change is listed from its height on.
fn programs_swapping(program: &str, at: u64) -> (::program::MockHost, abi::BlobId, abi::BlobId) {
    use ::program::{HashKind, MockHost, Origin, Program as _, Sibling};
    use programs_program::{CODE_KIND, Change, Entry, Genesis, Op, Programs, Scheduled};
    let store = MockHost::default();
    let entry = |code| Entry {
        program: program.into(),
        code,
        params: Vec::new(),
    };
    let running = blob_id(b"running code");
    let roles = MockHost::roles();
    let seated = roles.iter().map(|(_, seat)| Entry {
        program: seat.clone(),
        code: blob_id(seat.as_bytes()),
        params: Vec::new(),
    });
    let genesis = Genesis {
        programs: std::iter::once(entry(running)).chain(seated).collect(),
        blobs: Vec::new(),
        hooks: Vec::new(),
        roles,
        founder: None,
        params: Vec::new(),
    };
    Programs::init(
        &store.exec(programs_env(0, Origin::Root)),
        &abi::encode(&genesis),
    )
    .unwrap();
    let body = b"scheduled code";
    let scheduled = ::program::blob_id(HashKind::Sha256, CODE_KIND, body).unwrap();
    let blob = abi::Blob {
        kind: CODE_KIND.into(),
        body: body.to_vec(),
    };
    store.borrow_mut().blobs.insert(scheduled, blob);
    let held: Sibling = Box::new(move |_, _| {
        Ok(abi::encode(&::blobs::Reply::Held(Some(::blobs::Holding {
            bundle: 0,
            len: body.len() as u64,
            kind: CODE_KIND.into(),
            since: 1,
        }))))
    });
    store
        .borrow_mut()
        .siblings
        .insert(MockHost::role(abi::role::BLOBS), held);
    let readable: Sibling = Box::new(|_, _| {
        Ok(abi::encode(&::access::Reply::Readable(
            ::access::Readable {
                account: None,
                unread: Vec::new(),
            },
        )))
    });
    store
        .borrow_mut()
        .siblings
        .insert(MockHost::role(abi::role::ACCESS), readable);
    let unvoted: Sibling = Box::new(|_, _| {
        let settings = ::validators::Settings {
            queries: ::validators::QueryPolicy::Signed,
            limits: None,
            next_limits: None,
            block_time: None,
            next_block_time: None,
            start: None,
            web: None,
            protocol: None,
            core: None,
            turns: None,
            decisions: None,
        };
        let reply = ::validators::Reply::Settings(::validators::Open::of(&settings));
        Ok(abi::encode(&reply))
    });
    store
        .borrow_mut()
        .siblings
        .insert(MockHost::role(abi::role::VALIDATORS), unvoted);
    let swap = Op::ScheduleOver {
        scheduled: Scheduled {
            height: at,
            change: Change::Set(entry(scheduled)),
        },
        expected: Some(running),
    };
    let validators = Origin::Program(MockHost::role(abi::role::VALIDATORS));
    Programs::execute(&store.exec(programs_env(1, validators)), swap).unwrap();
    (store, running, scheduled)
}

/// Answers one request at `tip`: whether with the list of its programs.
fn serve_programs(
    stream: &mut std::net::TcpStream,
    programs: &::program::MockHost,
    tip: u64,
) -> bool {
    use super::super::kernel::tests::{read_request, respond};
    use ::program::Program as _;
    let (line, body) = read_request(stream);
    if line.starts_with("GET /v1/status ") {
        respond(stream, "200 OK", &abi::encode(&status(tip)));
        return false;
    }
    if !line.starts_with("POST /v1/query ") {
        respond(stream, "200 OK", &abi::encode(&None::<Vec<u8>>));
        return false;
    }
    let query: noded_client::wire::Query = abi::decode(&body).unwrap();
    let noded_client::wire::Ask::Signed(frame) = query.ask else {
        panic!("an unsigned query");
    };
    let frame: noded_client::wire::Frame = abi::decode(&frame).unwrap();
    let asked = abi::decode(&frame.body.payload).unwrap();
    let env = programs_env(tip + 1, ::program::Origin::Signed(frame.body.signer));
    let reply = programs_program::Programs::query(&programs.query(env), asked).unwrap();
    respond(stream, "200 OK", &abi::encode(&abi::encode(&reply)));
    matches!(reply, programs_program::Reply::Roster { .. })
}

#[test]
fn a_scheduled_swap_is_read_once_the_block_being_built_reaches_its_height() {
    let node = ProgramsNode::swapping("scheduled-swap", 5);
    let (roster, registry) = (Roster::default(), Registry::default());
    let code_at = |tip| node.code_at(tip, "scheduled-swap", &roster, &registry);
    assert_eq!(
        code_at(3),
        Some(node.running),
        "the block being built is below its height"
    );
    assert_eq!(
        code_at(4),
        Some(node.scheduled),
        "the block being built is at its height"
    );
    assert_eq!(
        code_at(9),
        Some(node.scheduled),
        "past it, no programs op since"
    );
}

#[test]
fn the_roster_is_due_again_at_its_next_scheduled_change() {
    let node = ProgramsNode::swapping("due-swap", 5);
    let (roster, registry) = (Roster::default(), Registry::default());
    assert!(roster.due(0), "a roster never read is due");
    node.code_at(2, "due-swap", &roster, &registry);
    assert!(!roster.due(2) && !roster.due(3), "the swap lands at 5");
    assert!(roster.due(4), "the block being built is at its height");
    node.code_at(4, "due-swap", &roster, &registry);
    assert!(!roster.due(1_000), "nothing more is scheduled");
}

#[test]
fn a_change_that_lands_while_the_list_is_read_is_due_at_the_next_block() {
    let node = ProgramsNode::swapping("swap-in-a-read", 5);
    let (roster, registry) = (Roster::default(), Registry::default());
    *node.tip_once_listed.lock().unwrap() = Some(4);
    let read = node.code_at(3, "swap-in-a-read", &roster, &registry);
    assert_eq!(read, Some(node.running), "the list came before the swap");
    assert!(roster.due(4), "nobody reads the list again for the swap");
}

/// A blob body as the node stores a program's code: `program <len>\0<body>`.
fn framed(body: &[u8]) -> Vec<u8> {
    let mut framed = format!("program {}\0", body.len()).into_bytes();
    framed.extend_from_slice(body);
    framed
}

pub(in crate::runtime) fn blob_id(body: &[u8]) -> abi::BlobId {
    use sha2::Digest as _;
    abi::BlobId::Sha256(sha2::Sha256::digest(framed(body)).into())
}

/// A program the node lists, its code a blob of `seed`'s.
fn listed(name: &str, seed: &str) -> ::programs::Entry {
    ::programs::Entry {
        program: name.into(),
        code: blob_id(seed.as_bytes()),
        params: Vec::new(),
    }
}

fn roles() -> abi::Roles {
    abi::Roles::from_iter([
        (abi::role::PROGRAMS, "roles-programs"),
        (abi::role::VALIDATORS, "roles-valset"),
        (abi::role::IDENTITY, "roles-identity"),
        (abi::role::BLOBS, "roles-blobs"),
        (abi::role::AWAITS, "roles-awaits"),
    ])
}

/// Roles move with no code moved, as a vote gives one or takes it, so each read of the roster asks them.
#[test]
fn the_roles_come_with_each_read_of_the_roster() {
    let listed = || vec![listed("roles-programs", "roles")];
    let node = FakeNode::with_roles(listed(), Vec::new(), offices(), Vec::new());
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert_eq!(roster.roles(), Some(roles()));
    assert_eq!(roster.offices(), Some(roles()));
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    let held = node.held.lock().unwrap();
    let asked = (held.roles_asked, held.scheduled_asked);
    assert_eq!(asked, (2, 2), "and so is the next scheduled change");
    drop(held);
    let given = RolesAnswer::Filled(vec![
        filled(abi::role::IDENTITY, "roles-identity", true),
        filled("messaging", "roles-conversations", false),
    ]);
    let voted = FakeNode::with_roles(listed(), Vec::new(), given, Vec::new());
    handle().block_on(read_roster(voted.asked_of.clone(), &roster, &registry));
    let identity = (abi::role::IDENTITY, "roles-identity");
    let every = abi::Roles::from_iter([identity, ("messaging", "roles-conversations")]);
    assert_eq!(roster.roles(), Some(every), "found by its role");
    let offices = abi::Roles::from_iter([identity]);
    assert_eq!(roster.offices(), Some(offices), "and asked nothing");
}

#[test]
fn the_list_is_asked_for_beside_the_roles() {
    let node = FakeNode::new(
        vec![listed("roles-programs", "beside")],
        Vec::new(),
        Vec::new(),
    );
    node.held.lock().unwrap().answers_together = true;
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert_eq!(roster.roles(), Some(roles()));
}

/// Where a code's sections lie never changes, so the index is read for a code that is new here alone.
#[test]
fn the_section_index_is_read_only_where_a_listed_code_is_new() {
    const PROGRAM: &str = "seat-tests-index-read-once";
    let (first, second) = (
        packed(PROGRAM, "First", &[]),
        packed(PROGRAM, "Second", &[]),
    );
    let blobs = vec![first.code, second.code];
    let node = FakeNode::new(vec![first.entry], Vec::new(), blobs).by_section();
    let (roster, registry) = (Roster::default(), Registry::default());
    let reads = || {
        let read = read_roster(node.asked_of.clone(), &roster, &registry);
        assert!(handle().block_on(read).is_some());
        node.held.lock().unwrap().sections_asked
    };
    assert_eq!(reads(), 1);
    assert_eq!(reads(), 1, "nothing new is listed");
    node.lists(vec![second.entry]);
    assert_eq!(reads(), 2);
}

#[test]
fn where_the_programs_role_tells_no_office_from_a_seat_every_role_is_an_office() {
    let node = FakeNode::with_roles(
        vec![listed("roles-programs", "older")],
        Vec::new(),
        RolesAnswer::Older(roles()),
        Vec::new(),
    );
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert_eq!(roster.roles(), Some(roles()));
    assert_eq!(roster.offices(), Some(roles()));
}

#[test]
fn a_roles_answer_refused_or_unreadable_lists_no_program_and_is_asked_again() {
    for answer in [RolesAnswer::Refused, RolesAnswer::Unreadable] {
        let node = FakeNode::with_roles(
            vec![listed("roles-unknown", "roles")],
            Vec::new(),
            answer,
            Vec::new(),
        );
        let (roster, registry) = (Roster::default(), Registry::default());
        handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
        assert_eq!(roster.roles(), None);
        assert!(
            roster.due(0),
            "a failed read is due again at the next block"
        );
        assert!(
            roster.lock().is_empty(),
            "no view loads while the role bindings are unknown"
        );
        assert!(lock(&registry).is_empty());
        handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
        assert_eq!(node.held.lock().unwrap().roles_asked, 2, "asked again");
    }
}

#[test]
fn a_finder_is_still_to_come_only_while_another_read_of_the_programs_follows() {
    let node = FakeNode::serving(
        "finder-of-an-unread-list",
        vec![listed("finder-unlisted", "finder")],
        Vec::new(),
        RolesAnswer::Refused,
        Vec::new(),
    );
    let network = &node.network;
    let told = crate::runtime::slot::follow_offers(&node.asked_of.chain);
    let is_to_come = || *network.finders_to_come().borrow() > 0;
    let is_refused = || {
        let read = read_roster(node.asked_of.clone(), &network.roster, &network.seats);
        handle().block_on(read).is_none()
    };
    network.notifiers.reached();
    assert!(is_to_come());
    assert!(is_refused());
    assert!(!is_to_come(), "no read lists its programs");

    lock(&network.connection).rev += 1;
    network.notifiers.reached();
    assert!(is_refused());
    assert!(is_to_come(), "the read before was the last node's");

    let asked_of = lock(&network.connection).clone();
    let unreached = Failure::Unreachable(noded_client::words::own("no route"));
    network.notifiers.unlisted(&asked_of, &unreached);
    assert!(is_to_come(), "the next block reads");
    network.notifiers.stop_all();
    assert!(!is_to_come());
    assert!(
        !told.has_changed().unwrap(),
        "whoever else is on this chain was told of this network's own"
    );
}

/// What a programs role answers a query it is older than.
fn unknown(stream: &mut std::net::TcpStream) {
    let refused = abi::Refusal::new(abi::reason::INVALID_INPUT, "Query did not decode");
    crate::runtime::kernel::tests::respond(stream, "400 Bad Request", &abi::encode(&refused));
}

fn renames_of(answers: &Answers) -> ::programs::Reply {
    ::programs::Reply::Renames(
        answers
            .programs
            .iter()
            .filter_map(|entry| {
                let (_, name) = entry.program.split_once('/')?;
                Some((name.to_owned(), entry.program.clone()))
            })
            .collect(),
    )
}

#[test]
fn a_failed_renames_read_lands_nothing_and_is_asked_again() {
    let node = FakeNode::new(
        vec![listed("owner/renames-retried", "renames-retried")],
        Vec::new(),
        Vec::new(),
    );
    node.held.lock().unwrap().renames_failing = 1;
    let (roster, registry) = (Roster::default(), Registry::default());
    let first = handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert!(first.is_none(), "a read whose renames failed lands nothing");
    assert!(roster.lock().is_empty(), "the roster keeps what it had");
    let again = handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert!(again.is_some(), "the next read lands");
    assert_eq!(node.held.lock().unwrap().renames_asked, 2, "asked again");
    assert_eq!(roster.current("renames-retried"), "owner/renames-retried");
}

#[test]
fn programs_that_were_not_read_say_why_until_a_read_lists_them() {
    use crate::runtime::ProgramList;
    let (before, after) = ("unread-before", "unread-after");
    let node = FakeNode::new(
        vec![listed(before, before), listed(after, after)],
        Vec::new(),
        Vec::new(),
    );
    node.held.lock().unwrap().renames_failing = 1;
    let network = &node.network;
    let read = || {
        let asked_of = node.asked_of.clone();
        handle().block_on(read_roster(asked_of, &network.roster, &network.seats))
    };
    let failure = |seat: &Arc<Mutex<Mounted>>| match &lock(seat).slot {
        Slot::Failed(failure) => Some(failure.to_string()),
        _ => None,
    };
    let waiting = mounted(network, before, 3);
    assert_eq!(failure(&waiting), None, "its list is still asked for");
    assert!(read().is_none(), "the list's first read failed");
    let list = network.roster.list();
    let says_nothing = matches!(list, ProgramList::Coming | ProgramList::Read);
    assert!(
        !says_nothing,
        "a network whose list was not read says nothing"
    );
    let why = failure(&waiting);
    assert!(why.is_some(), "the pane that waited for the list");
    let opened = mounted(network, after, 4);
    assert_eq!(failure(&opened), why, "a pane opened after it failed");
    network.roster.asked_again();
    assert_eq!(network.roster.list(), ProgramList::AskedAgain);
    node.held.lock().unwrap().renames_failing = 1;
    assert!(read().is_none());
    assert_eq!(
        network.roster.list(),
        list,
        "the read the person asked for failed, and the list does not say so"
    );
    network.views_start_over();
    assert_eq!(network.roster.list(), ProgramList::Coming);
    assert_eq!(failure(&waiting), None, "said to who read before");
    node.held.lock().unwrap().renames_failing = 1;
    assert!(read().is_none());
    assert_eq!(network.roster.list(), list, "who reads now is told too");
    assert_eq!(failure(&waiting), why, "the pane that started over");
    assert!(read().is_some(), "the next read lists them");
    assert_eq!(network.roster.list(), ProgramList::Read);
    for seat in [&waiting, &opened] {
        assert_ne!(
            failure(seat),
            why,
            "a listed program still says why its list failed"
        );
    }
}

#[test]
fn a_list_that_was_read_stands_through_a_read_that_fails() {
    use crate::runtime::ProgramList;
    let node = FakeNode::new(
        vec![listed("read-once", "read-once")],
        Vec::new(),
        Vec::new(),
    );
    let network = &node.network;
    let read = |asked_of| handle().block_on(read_roster(asked_of, &network.roster, &network.seats));
    let first = node.asked_of.clone();
    let reconnected = Connection {
        rev: first.rev + 1,
        ..first.clone()
    };
    assert!(read(first).is_some());
    node.held.lock().unwrap().renames_failing = 1;
    assert!(read(reconnected).is_none());
    assert_eq!(
        node.held.lock().unwrap().renames_failing,
        0,
        "the read failed"
    );
    assert_eq!(
        network.roster.list(),
        ProgramList::Read,
        "the programs it listed are listed still"
    );
    network.roster.asked_again();
    assert_eq!(network.roster.list(), ProgramList::Read);
    assert!(network.roster.program_listing("read-once").read());
}

#[test]
fn a_network_taken_up_again_lists_what_its_node_listed_until_the_node_answers() {
    use crate::runtime::ProgramList;
    const KEPT: &str = "seat-tests-kept";
    const OTHER: &str = "seat-tests-not-kept";
    let packed = packed(KEPT, "Kept", &[]);
    let (code, view) = (packed.entry.code, packed.view);
    let node = FakeNode::new(vec![packed.entry], Vec::new(), vec![packed.code]).by_section();
    node.network.opens(KEPT);
    let read = |asked_of: &Connection, roster: &Roster, registry: &Registry| {
        handle().block_on(read_roster(asked_of.clone(), roster, registry))
    };
    let kept_seat = |registry: &Registry| {
        let seat = lock(registry)[&(KEPT, 0)].clone();
        wait_for_seat(&seat, |seat| !seat.slot.loading());
        seat
    };
    let (roster, registry) = (Roster::default(), Registry::default());
    assert!(roster.recalls());
    handle().block_on(list_kept(&node.asked_of, &roster, &registry));
    assert!(roster.lock().is_empty(), "nothing was kept yet");
    assert_eq!(roster.list(), ProgramList::Coming);
    assert!(!roster.recalls(), "it waits for the node, not this device");
    assert!(read(&node.asked_of, &roster, &registry).is_some());
    kept_seat(&registry);

    let mut asked_of = node.asked_of.clone();
    let components = crate::backend::views::Components::new(
        asked_of.client.clone().unwrap(),
        &asked_of.chain,
        false,
    );
    asked_of.components = Some(Arc::new(components));
    let (roster, registry) = (Roster::default(), Registry::default());
    let other = Mounted::seat();
    lock(&registry).insert((OTHER, 7602), other.clone());
    handle().block_on(list_kept(&asked_of, &roster, &registry));
    assert!(roster.lists(KEPT) && !roster.recalls());
    assert_eq!(
        roster.list(),
        ProgramList::Coming,
        "the node is still asked"
    );
    let seat = kept_seat(&registry);
    assert!(landed(&lock(&seat)).starts_with("compiled Kept"));
    assert_eq!(node.lengths_read_of(&code), [view], "its code was here");
    assert!(lock(&other).slot.loading(), "it waits for the node's list");

    node.held.lock().unwrap().renames_failing = 1;
    assert!(read(&asked_of, &roster, &registry).is_none());
    assert_ne!(roster.list(), ProgramList::Read);
    assert!(roster.lists(KEPT));
    assert!(landed(&lock(&seat)).starts_with("compiled Kept"));
    assert!(matches!(lock(&other).slot, Slot::Failed(..)));

    let generation = lock(&seat).generation;
    assert!(read(&asked_of, &roster, &registry).is_some());
    assert_eq!(roster.list(), ProgramList::Read);
    assert_eq!(
        lock(&seat).generation,
        generation,
        "the same code loads once"
    );
}

#[test]
fn a_kept_lists_code_is_drawn_after_the_index_names_another() {
    const PROGRAM: &str = "seat-tests-index-moved-on";
    let (kept, set) = (packed(PROGRAM, "Kept", &[]), packed(PROGRAM, "Set", &[]));
    let set_code = set.entry.code;
    let blobs = vec![kept.code, set.code];
    let node = FakeNode::new(vec![kept.entry], Vec::new(), blobs).by_section();
    let mut asked_of = node.asked_of.clone();
    let first = &node.network;
    handle().block_on(read_roster(asked_of.clone(), &first.roster, &first.seats));
    node.lists(vec![set.entry]);

    let client = asked_of.client.clone().unwrap();
    let components = crate::backend::views::Components::new(client, &asked_of.chain, false);
    let components = Arc::new(components);
    asked_of.components = Some(components.clone());
    let again = network_asking(&asked_of);
    let asked_of = lock(&again.connection).clone();
    handle().block_on(list_kept(&asked_of, &again.roster, &again.seats));
    let another_view_asks = async {
        let signer = asked_of.signer();
        components
            .indexed(&set_code, &asked_of.network, &*signer)
            .await
    };
    handle().block_on(another_view_asks).unwrap();
    let seat = mounted(&again, PROGRAM, 7603);
    wait_for_seat(&seat, |seat| {
        !matches!(seat.slot, Slot::Faced) && !seat.slot.loading()
    });
    let drawn = landed(&lock(&seat));
    assert!(drawn.starts_with("compiled Kept"), "{drawn}");
}

#[test]
fn a_network_taken_up_again_draws_its_rows_from_this_device_before_any_code_is_read() {
    const SEEN: &str = "seat-tests-kept-face";
    const VIEWLESS: &str = "seat-tests-kept-viewless";
    const ICON: &str = "icons/hammer.svg";
    let unheld = [SEEN, VIEWLESS].map(|program| listed(program, program));
    let node = FakeNode::new(unheld.into(), Vec::new(), Vec::new()).by_section();
    let first = node.network.clone();
    handle().block_on(read_roster(
        node.asked_of.clone(),
        &first.roster,
        &first.seats,
    ));
    let view = view_declaring("Kept", ICON, Tint::Orange, "");
    let said = manifest_text(&view).map(str::to_owned);
    let components = node.asked_of.components.clone().unwrap();
    components.keep_faces(vec![(SEEN.into(), said), (VIEWLESS.into(), None)]);

    let again = network_asking(&node.asked_of);
    let asked_of = lock(&again.connection).clone();
    handle().block_on(list_kept(&asked_of, &again.roster, &again.seats));
    let rows = again.rail(&again.roster);
    let row = |program| rows.iter().find(|row| row.program == program).unwrap();
    let seen = row(SEEN);
    assert_eq!(seen.label.english(), "Kept");
    assert_eq!((seen.icon.as_str(), seen.tint), (ICON, Tint::Orange));
    assert_eq!(seen.ships, Ships::View);
    assert_eq!(row(VIEWLESS).ships, Ships::Nothing);
}

#[test]
fn a_row_keeps_its_face_over_a_reconnect_and_new_code_until_the_new_code_says_another() {
    const PROGRAM: &str = "seat-tests-face-stays";
    let (one, two) = (packed(PROGRAM, "One", &[]), packed(PROGRAM, "Two", &[]));
    let (updated, two_code) = (two.entry.clone(), two.code);
    let node = |entry, blobs| FakeNode::new(vec![entry], Vec::new(), blobs).by_section();
    let first = node(one.entry, vec![one.code]);
    let without_its_code = node(updated.clone(), Vec::new());
    let with_its_code = node(updated, vec![two_code]);
    let network = first.network.clone();
    let connect = |node: &FakeNode| {
        let asked_of = {
            let mut connection = lock(&network.connection);
            let (rev, on) = (connection.rev + 1, connection.on.clone());
            *connection = Connection {
                rev,
                on,
                ..node.asked_of.clone()
            };
            connection.clone()
        };
        handle().block_on(read_roster(asked_of, &network.roster, &network.seats));
    };
    let seat = || lock(&network.seats)[&(PROGRAM, 0)].clone();
    let says = |name: &str| match network.faces.of(PROGRAM) {
        Some(Face::View { listing, .. }) => listing.name.english().starts_with(name),
        _ => false,
    };
    let label = || {
        let row = network.rail(&network.roster).remove(0);
        row.label.english()
    };

    connect(&first);
    wait_for_seat(&seat(), |_| says("One"));
    let said_first = label();
    assert!(said_first.starts_with("One"), "{said_first}");

    connect(&without_its_code);
    assert_eq!(label(), said_first, "its new code is not read yet");
    let components = without_its_code.asked_of.components.clone().unwrap();
    let kept = handle().block_on(components.recall_faces());
    assert_eq!(kept.len(), 1, "the node taken up keeps the faces too");

    let begun = lock(&seat()).generation;
    connect(&with_its_code);
    let begun_again = lock(&seat()).generation > begun;
    assert!(begun_again, "a new connection asks for the code once more");
    wait_for_seat(&seat(), |_| says("Two"));
    assert!(label().starts_with("Two"), "{}", label());
}

#[test]
fn a_load_that_moved_on_says_nothing_of_its_program() {
    const PROGRAM: &str = "seat-tests-says-late";
    let network = crate::runtime::Network::new();
    let asked_of = lock(&network.connection).clone();
    let view = view_declaring("Late", "", Tint::None, "");
    let manifest = manifest_text(&view);
    let seat = Mounted::seat();
    let mut locked = lock(&seat);
    let late = locked.start();
    let current = locked.start();
    assert!(!locked.says(late, PROGRAM, &asked_of, None, manifest));
    assert!(network.faces.of(PROGRAM).is_none());
    assert!(locked.says(current, PROGRAM, &asked_of, None, manifest));
    assert!(
        !locked.says(current, PROGRAM, &asked_of, None, manifest),
        "said again is no other face"
    );
}

#[test]
fn a_program_renamed_twice_names_its_newest_old_id_first() {
    let roster = Roster::default();
    roster.renamed(vec![
        ("first".into(), "owner/third".into()),
        ("owner/second".into(), "owner/third".into()),
    ]);
    assert_eq!(
        roster.renamed_from("owner/third"),
        ["owner/second", "first"]
    );
}

#[test]
fn a_renamed_programs_role_still_answers_renames() {
    let node = FakeNode::new(
        vec![listed("owner/role-renamed", "role-renamed")],
        Vec::new(),
        Vec::new(),
    );
    node.held.lock().unwrap().programs_at = Some("owner/programs".into());
    let (roster, registry) = (Roster::default(), Registry::default());
    let read = handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert!(read.is_some(), "the roster read did not land");
    assert_eq!(roster.current("role-renamed"), "owner/role-renamed");
}

#[test]
fn a_programs_role_that_knows_no_renames_reads_as_none() {
    let node = FakeNode::new(
        vec![listed("renames-unknown", "renames-unknown")],
        Vec::new(),
        Vec::new(),
    );
    node.held.lock().unwrap().renames_unknown = true;
    let (roster, registry) = (Roster::default(), Registry::default());
    let read = handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert!(
        read.is_some(),
        "an older programs role's refusal reads as no renames"
    );
    assert_eq!(roster.current("renames-unknown"), "renames-unknown");
}

#[test]
fn a_roster_read_keeps_the_renames_its_programs_role_answers() {
    let node = FakeNode::new(
        vec![
            listed("renames-kept", "renames-kept"),
            listed("owner/renames-moved", "renames-moved"),
        ],
        Vec::new(),
        Vec::new(),
    );
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert_eq!(
        roster.renamed_from("owner/renames-moved"),
        ["renames-moved"]
    );
    assert!(roster.renamed_from("renames-kept").is_empty());
    assert_eq!(roster.current("renames-moved"), "owner/renames-moved");
    assert_eq!(roster.current("renames-kept"), "renames-kept");
}

#[test]
fn a_misspelled_id_is_left_off_the_roster() {
    let node = FakeNode::new(
        vec![
            listed("\nSystem", "misspelled-newline"),
            listed("a b", "misspelled-space"),
            listed("System", "misspelled-capital"),
            listed("spelled-ok", "spelled-ok"),
            listed("owner/spelled-ok", "owner-spelled-ok"),
            listed("a/b/c", "misspelled-two-owners"),
            listed("/name", "misspelled-empty-owner"),
            listed("Owner/name", "misspelled-capital-owner"),
        ],
        vec![::programs::View {
            name: "Misspelled View".into(),
            view: blob_id(b"misspelled-view"),
        }],
        Vec::new(),
    );
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    let names: Vec<String> = roster.lock().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, ["spelled-ok", "owner/spelled-ok"]);
    assert_eq!(
        node.network.rail(&roster).len(),
        2,
        "the rail lists what was kept"
    );
    let mut seats: Vec<&str> = lock(&registry)
        .keys()
        .map(|(program, _)| *program)
        .collect();
    seats.sort_unstable();
    assert_eq!(seats, ["owner/spelled-ok", "spelled-ok"]);
}

/// Claim: the consent card names the program whose view asks by the seat
/// that view runs in (`view.program`), and a seat is only made from the
/// roster: a program listed as `"\nSystem"`, whose card would end the line
/// after "Program " and read "System asks …" below it, gets no seat, so no
/// view is ever loaded to ask as it.
#[test]
fn a_newline_id_never_gets_a_seat_to_ask_from() {
    let node = FakeNode::new(
        vec![listed("\nSystem", "newline-asker")],
        Vec::new(),
        Vec::new(),
    );
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert!(lock(&registry).is_empty(), "seated: its view could ask");
    assert!(roster.lock().is_empty(), "listed");
}

#[test]
fn a_long_roster_is_taken_whole_and_read_in_one_request_a_blob_at_a_time() {
    let programs = (0..1000)
        .map(|n| listed(&format!("long-roster-{n:04}"), &format!("long-roster-{n}")))
        .collect();
    let node = FakeNode::new(programs, Vec::new(), Vec::new());
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    let listed = 1000;
    assert_eq!(roster.lock().len(), listed, "the roster is taken whole");
    assert_eq!(
        node.network.rail(&roster).len(),
        listed,
        "the rail lists every program"
    );
    assert_eq!(lock(&registry).len(), listed, "every program is seated");
    node.wait_until(|held| held.now == 1);
    node.let_one_go();
    node.wait_until(|held| held.asked == 2);
    let held = node.held.lock().unwrap();
    assert_eq!(held.blob_requests, 1, "one request for every program");
    assert_eq!(held.most, 1, "{} blobs held at once", held.most);
}

#[test]
fn a_roster_read_asks_its_preloads_in_the_rosters_order() {
    let names: Vec<String> = (0..16)
        .map(|n| format!("seat-tests-order-{n:02}"))
        .collect();
    let programs = names.iter().map(|name| listed(name, name)).collect();
    let node = FakeNode::new(programs, Vec::new(), Vec::new());
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    node.wait_until(|held| held.now == 1);
    let asked = node.held.lock().unwrap().blobs_asked.clone();
    let in_order: Vec<abi::BlobId> = names.iter().map(|name| blob_id(name.as_bytes())).collect();
    assert_eq!(asked, [in_order], "one request, in the roster's order");
}

#[test]
fn claimed_loads_run_no_more_at_once_than_the_loaders() {
    let loaders = super::super::loaders();
    let node = FakeNode::new(Vec::new(), Vec::new(), Vec::new());
    for n in 0..=loaders {
        let seed = format!("seat-tests-loader-{n}");
        let seat = Mounted::seat();
        let generation = {
            let mut locked = lock(&seat);
            locked.instance = 7;
            locked.start()
        };
        queue(Load {
            program: intern(&seed),
            seat,
            generation,
            asked_of: node.asked_of.clone(),
            code: Some((blob_id(seed.as_bytes()), true)),
        });
    }
    node.wait_until(|held| held.now == loaders);
    node.let_one_go();
    node.wait_until(|held| held.asked == loaders + 1);
    let (_, most) = node.held();
    assert_eq!(
        most, loaders,
        "{most} loads ran at once, past the {loaders} loaders"
    );
}

#[test]
fn loads_that_wait_for_their_code_hold_no_loader() {
    let views: Vec<Vec<u8>> = (0..=super::super::loaders())
        .map(|n| view_declaring(&format!("waits for its code {n}"), "", Tint::None, ""))
        .collect();
    let node = FakeNode::new(Vec::new(), Vec::new(), views.clone());
    let runner = crate::contract::test_runner();
    let another_compiles = futures::executor::block_on(runner.another_compiles());
    let mut seats = Vec::new();
    for (n, view) in views.iter().enumerate() {
        let seat = Mounted::seat();
        let generation = {
            let mut locked = lock(&seat);
            locked.instance = 7;
            locked.start()
        };
        seats.push(seat.clone());
        queue(Load {
            program: intern(&format!("seat-tests-waits-{n}")),
            seat,
            generation,
            asked_of: node.asked_of.clone(),
            code: Some((blob_id(view), true)),
        });
    }
    for seat in &seats {
        wait_for_seat(seat, |seat| matches!(seat.slot, Slot::Compiling));
    }
    drop(another_compiles);
    for seat in &seats {
        wait_for_seat(seat, |seat| !seat.slot.loading());
        assert!(!matches!(lock(seat).slot, Slot::Failed(..)));
    }
}

/// A load a node never answers does not hold the roster read that queued
/// it: the read returns, and with it the per-block latch
/// (`RosterReads`), so the next block is checked.
#[test]
fn a_stalled_load_does_not_hold_the_roster_read() {
    let node = FakeNode::new(
        vec![listed("stalled-load", "stalled")],
        Vec::new(),
        Vec::new(),
    );
    let asked_of = node.asked_of.clone();
    let (read, returned) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        handle().block_on(read_roster(
            asked_of,
            &Roster::default(),
            &Registry::default(),
        ));
        let _ = read.send(());
    });
    returned
        .recv()
        .expect("the roster read waited on the load it queued");
    node.wait_for_held(|held| held == 1);
}

fn unserved() -> abi::BlobId {
    let test = std::thread::current();
    blob_id(format!("never served, asked by {}", test.name().unwrap_or("main")).as_bytes())
}

/// A view whose manifest says `name`, `icon` (none when empty), `tint`
/// and a 320px minimum, its `init` the instructions given; its other
/// exports trap.
fn view_declaring(name: &str, icon: &str, tint: Tint, init: &str) -> Vec<u8> {
    let manifest = format!(
        "ducktape.view.manifest\\n{name}\\n\\n\\n320\\n{}\\n\\n{icon}\\n{}",
        wire::WIRE_LEVEL,
        tint.as_str()
    );
    wat::parse_str(format!(
        r#"(module
        (@custom "{}" "{manifest}")
        (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        (func (export "init") {init})
        (func (export "tick") (param i32 i32) (result i64) unreachable)
        (func (export "snapshot") (result i64) unreachable)
        (func (export "restore") (param i32 i32) (result i64) unreachable))"#,
        wire::manifest::MANIFEST_SECTION
    ))
    .unwrap()
}

pub(in crate::runtime) struct Packed {
    pub(in crate::runtime) entry: ::programs::Entry,
    pub(in crate::runtime) code: Vec<u8>,
    pub(in crate::runtime) view: u64,
    pub(in crate::runtime) face: u64,
}

pub(in crate::runtime) fn packed(program: &str, name: &str, beside: &[(&str, &[u8])]) -> Packed {
    use crate::backend::views::{VIEW_SECTION, section};
    let name = format!("{name} {}", std::process::id());
    let view = view_declaring(&name, "", Tint::None, "");
    let face = section(&view, wire::manifest::MANIFEST_SECTION).unwrap();
    let mut code = b"\0asm\x01\0\0\0".to_vec();
    let lifted = [
        (VIEW_SECTION, view.as_slice()),
        (wire::manifest::MANIFEST_SECTION, face),
    ];
    for (name, data) in lifted.iter().chain(beside) {
        code.push(0);
        code.extend(leb(1 + name.len() + data.len()));
        code.extend(leb(name.len()));
        code.extend_from_slice(name.as_bytes());
        code.extend_from_slice(data);
    }
    Packed {
        entry: ::programs::Entry {
            program: program.into(),
            code: blob_id(&code),
            params: Vec::new(),
        },
        view: view.len() as u64,
        face: face.len() as u64,
        code,
    }
}

fn leb(mut n: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while n > 0x7f {
        bytes.push((n & 0x7f) as u8 | 0x80);
        n >>= 7;
    }
    bytes.push(n as u8);
    bytes
}

#[test]
fn a_program_never_opened_here_costs_its_face_and_an_opened_one_its_code_ahead() {
    const NEVER: &str = "seat-tests-never-opened";
    const ONCE: &str = "seat-tests-opened-once";
    let (never, once) = (packed(NEVER, "Never", &[]), packed(ONCE, "Once", &[]));
    let (never_code, once_code) = (never.entry.code, once.entry.code);
    let node = FakeNode::new(
        vec![never.entry, once.entry],
        Vec::new(),
        vec![never.code, once.code],
    )
    .by_section();
    let network = node.network.clone();
    network.opens(ONCE);
    let read = || {
        let asked_of = lock(&network.connection).clone();
        handle().block_on(read_roster(asked_of, &network.roster, &network.seats));
    };
    read();
    let seat = |program| lock(&network.seats)[&(program, 0)].clone();
    for seat in [seat(NEVER), seat(ONCE)] {
        wait_for_seat(&seat, |seat| !seat.slot.loading());
    }
    assert_eq!(landed(&lock(&seat(NEVER))), "faced");
    let shown = landed(&lock(&seat(ONCE)));
    assert!(shown.starts_with("compiled Once"), "{shown}");
    assert_eq!(node.lengths_read_of(&never_code), [never.face]);
    assert_eq!(node.lengths_read_of(&once_code), [once.view]);
    let rail = network.rail(&network.roster);
    let row = rail.iter().find(|row| row.program == NEVER).unwrap();
    let label = row.label.english();
    assert!(label.starts_with("Never"), "{label}");
    assert_eq!((row.note, row.ships), (None, Ships::View));
    assert_eq!(row.prep, Prep::Settled);
    let pane = mounted(&network, NEVER, 7601);
    wait_for_seat(&pane, |seat| !matches!(seat.slot, Slot::Faced));
    let shown = landed(&lock(&pane));
    assert!(shown.starts_with("compiled Never"), "{shown}");
    assert_eq!(
        node.lengths_read_of(&never_code),
        [never.face, never.view],
        "the pane that opened it did not read its code"
    );
    assert!(network.opened_here(NEVER), "opening it was not kept");
}

#[test]
fn try_again_asks_the_node_for_what_a_read_ahead_of_the_pane_did_not_bring() {
    const PROGRAM: &str = "seat-tests-read-ahead-failed";
    let packed = packed(PROGRAM, "Came", &[]);
    let code = packed.entry.code;
    let node = FakeNode::new(vec![packed.entry], Vec::new(), vec![packed.code]).by_section();
    let network = node.network.clone();
    let asked_of = lock(&network.connection).clone();
    let components = asked_of.components.clone().unwrap();
    handle().block_on(read_roster(asked_of, &network.roster, &network.seats));
    let listed = lock(&network.seats)[&(PROGRAM, 0)].clone();
    wait_for_seat(&listed, |seat| !seat.slot.loading());

    node.cuts_ranges_off(true);
    let view = crate::backend::views::Component::View;
    let ahead = handle().block_on(components.prefetch(&[(code, false)], view));
    assert!(ahead[&(code, false)].is_err());
    let pane = mounted(&network, PROGRAM, 7605);
    let settled = |seat: &Mounted| !matches!(seat.slot, Slot::Faced) && !seat.slot.loading();
    wait_for_seat(&pane, settled);
    let shown = landed(&lock(&pane));
    assert!(shown.starts_with("failed"), "{shown}");

    node.cuts_ranges_off(false);
    retry(&network, PROGRAM, 7605);
    wait_for_seat(&pane, settled);
    let shown = landed(&lock(&pane));
    assert!(shown.starts_with("compiled Came"), "{shown}");
}

#[test]
fn a_pane_asks_the_node_for_a_view_that_failed_before_anyone_opened_it() {
    const PROGRAM: &str = "seat-tests-failed-unopened";
    let packed = packed(PROGRAM, "Came", &[]);
    let node = FakeNode::new(vec![packed.entry], Vec::new(), vec![packed.code]).by_section();
    let network = node.network.clone();
    let asked_of = lock(&network.connection).clone();
    node.cuts_ranges_off(true);
    handle().block_on(read_roster(asked_of, &network.roster, &network.seats));
    let unopened = lock(&network.seats)[&(PROGRAM, 0)].clone();
    let settled = |seat: &Mounted| !matches!(seat.slot, Slot::Faced) && !seat.slot.loading();
    wait_for_seat(&unopened, settled);
    let shown = landed(&lock(&unopened));
    assert!(shown.starts_with("failed"), "{shown}");

    node.cuts_ranges_off(false);
    let pane = mounted(&network, PROGRAM, 7606);
    wait_for_seat(&pane, settled);
    let shown = landed(&lock(&pane));
    assert!(shown.starts_with("compiled Came"), "{shown}");
}

/// The code of neither program came as the app started. Whoever asks for one of them again, by opening it or by Try
/// again, has the next block ask for the other, whose name and icon the sidebar lacks and nobody would press for.
#[test]
fn a_view_asked_for_again_brings_what_else_did_not_come() {
    const ASKED: &str = "seat-tests-asked-again";
    const BESIDE: &str = "seat-tests-beside-it";
    const PANE: u64 = 7608;
    let (asked, beside) = (packed(ASKED, "Asked", &[]), packed(BESIDE, "Beside", &[]));
    let node = FakeNode::new(
        vec![asked.entry, beside.entry],
        Vec::new(),
        vec![asked.code, beside.code],
    )
    .by_section();
    let network = node.network.clone();
    let reads_the_list = || {
        let asked_of = lock(&network.connection).clone();
        handle().block_on(read_roster(asked_of, &network.roster, &network.seats));
    };
    let seat = |program, instance| lock(&network.seats)[&(program, instance)].clone();
    let came = |seat: &Mounted| matches!(seat.slot, Slot::Faced | Slot::Compiled(_));
    let did_not_come = |program, instance| {
        let seat = seat(program, instance);
        wait_for_seat(&seat, came);
        lock(&seat).load_failed(
            program,
            None,
            Unloaded {
                hash: None,
                failure: Failure::NotHeld,
            },
        );
    };
    reads_the_list();
    did_not_come(ASKED, 0);
    did_not_come(BESIDE, 0);
    assert!(!network.roster.due(1), "nothing asks for them by itself");
    mounted(&network, ASKED, PANE);
    assert!(network.roster.due(1), "opening one asks for it alone");
    reads_the_list();
    wait_for_seat(&seat(BESIDE, 0), came);

    did_not_come(ASKED, PANE);
    did_not_come(BESIDE, 0);
    assert!(!network.roster.due(1), "nothing asks for them by itself");
    retry(&network, ASKED, PANE);
    assert!(network.roster.due(1), "Try again asks for one alone");
    reads_the_list();
    wait_for_seat(&seat(BESIDE, 0), came);
}

#[test]
fn a_pane_left_before_its_code_came_leaves_its_seat_listed() {
    let seat = Mounted::seat();
    let mut locked = lock(&seat);
    locked.instance = 7;
    locked.slot = Slot::Faced;
    let loading = locked.start();
    locked.leave();
    assert!(locked.step_back());
    assert_eq!(landed(&locked), "faced");
    assert_eq!(locked.instance, 0);
    assert_ne!(locked.generation, loading, "its load still lands");
}

/// A program no pane has opened is compiled for the rail and never
/// started: its `init` does not run. Here `init` traps, so a load that
/// started the view fails: the preload lands compiled, named by its
/// manifest, and only the load of the pane that claims the seat runs
/// `init`, and fails on it.
#[test]
fn an_unopened_program_runs_no_init() {
    let view = view_declaring("Lazy", "", Tint::None, "unreachable");
    let code = blob_id(&view);
    let listed = ::programs::View {
        name: "lazy-view".into(),
        view: code,
    };
    let node = FakeNode::new(Vec::new(), vec![listed], vec![view]);
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    let seat = lock(&registry)[&("lazy-view", 0)].clone();
    wait_for_seat(&seat, |seat| !seat.slot.loading());
    let compiled = match &lock(&seat).slot {
        Slot::Compiled(view) => {
            let listing = &view.listing;
            Some((
                listing.name.clone(),
                listing.icon.is_empty(),
                listing.min_width,
            ))
        }
        _ => None,
    };
    assert_eq!(
        compiled,
        Some((Phrase::as_is("Lazy"), true, 320)),
        "the unopened view did not land compiled and unstarted"
    );
    // asked again (the seat not yet asked of this node, as on a reconnect):
    // compiled again, still unstarted, though the seat holds its code
    let mut landed = {
        let mut locked = lock(&seat);
        locked.rev = locked.rev.wrapping_add(1);
        locked.wake.subscribe()
    };
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    futures::executor::block_on(landed.changed()).expect("the second preload landed");
    assert!(
        matches!(&lock(&seat).slot, Slot::Compiled(_)),
        "a preload over the compiled seat started the view"
    );
    // a pane claims the seat: its load starts the view
    let generation = {
        let mut locked = lock(&seat);
        locked.instance = 7;
        locked.start()
    };
    queue(Load {
        program: "lazy-view",
        seat: seat.clone(),
        generation,
        asked_of: node.asked_of.clone(),
        code: Some((code, true)),
    });
    start_parked(&seat, "lazy-view");
    assert!(
        matches!(&lock(&seat).slot, Slot::Failed(failure) if failure.to_string().contains("init trapped")),
        "the claiming pane's load ran init"
    );
    // the fetch kept the blob in the developer's own cache: it goes
    let kept = crate::backend::dirs()
        .cache
        .join("programs")
        .join(abi::hex(code.digest()));
    let _ = std::fs::remove_file(&kept);
}

/// A rail row's icon and tint are the ones its view's manifest declares,
/// read with its name as the seat lands compiled and kept once a pane has
/// started the view; a view that declares none has none.
#[test]
fn a_rail_row_carries_the_icon_and_tint_its_views_manifest_declares() {
    const ICON: &str = "icons/hammer.svg";
    let views = [
        (
            "iconed-view",
            view_declaring("Iconed", ICON, Tint::Orange, ""),
        ),
        ("plain-view", view_declaring("Plain", "", Tint::None, "")),
    ];
    let listed = views
        .iter()
        .map(|(name, view)| ::programs::View {
            name: (*name).into(),
            view: blob_id(view),
        })
        .collect();
    let blobs = views.iter().map(|(_, view)| view.clone()).collect();
    let node = FakeNode::new(Vec::new(), listed, blobs);
    let network = node.network.clone();
    handle().block_on(read_roster(
        node.asked_of.clone(),
        &network.roster,
        &network.seats,
    ));
    for (program, _) in &views {
        let seat = lock(&network.seats)[&(*program, 0)].clone();
        wait_for_seat(&seat, |seat| !seat.slot.loading());
    }
    let icon = |program: &str| {
        let rows = network.rail(&network.roster);
        let row = rows.iter().find(|row| row.program == program);
        let row = row.expect("a listed view");
        (row.icon.clone(), row.tint)
    };
    assert_eq!(
        icon("iconed-view"),
        (ICON.into(), Tint::Orange),
        "compiled, not started"
    );
    assert_eq!(
        icon("plain-view"),
        (String::new(), Tint::None),
        "its manifest declares none"
    );
    // a pane claims the seat: the view its load starts is that manifest's
    let seat = lock(&network.seats)[&("iconed-view", 0)].clone();
    let generation = {
        let mut locked = lock(&seat);
        locked.instance = 7;
        locked.start()
    };
    queue(Load {
        program: "iconed-view",
        seat: seat.clone(),
        generation,
        asked_of: node.asked_of.clone(),
        code: Some((blob_id(&views[0].1), true)),
    });
    start_parked(&seat, "iconed-view");
    assert!(matches!(lock(&seat).slot, Slot::Ready(_)));
    assert_eq!(icon("iconed-view"), (ICON.into(), Tint::Orange), "started");
    for (_, view) in &views {
        // the fetch kept the blob in the developer's own cache: it goes
        let kept = crate::backend::dirs()
            .cache
            .join("programs")
            .join(abi::hex(blob_id(view).digest()));
        let _ = std::fs::remove_file(&kept);
    }
}

/// A program's code read once is read off the disk after: the cache keeps
/// the blob as the node framed it (`program`, not `blob`), so it hashes to
/// its id. Re-framed as a `blob`, no program ever did, and every view load
/// fetched its whole program from the node again.
#[test]
fn a_program_read_once_is_read_off_the_disk() {
    let body = b"\0asm\x01\0\0\0 a program read once".to_vec();
    let code = blob_id(&body);
    let kept = crate::backend::dirs()
        .cache
        .join("programs")
        .join(abi::hex(code.digest()));
    let _ = std::fs::remove_file(&kept);
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![body.clone()]);
    let client = node.asked_of.client.clone().unwrap();
    let read = || {
        handle()
            .block_on(crate::backend::blobs::kept_bytes(&client, &code))
            .map(|(blob, from)| (blob.to_vec(), from))
    };
    let first = read();
    let again = read();
    let _ = std::fs::remove_file(&kept);
    assert_eq!(first.unwrap(), (body.clone(), "node"));
    assert_eq!(again.unwrap(), (body, "disk"), "the node was asked again");
}

/// A program's code the cache cannot keep (a full disk; here a file where
/// its folder goes) is read all the same: whole off the node, hashed, as
/// before there was a cache. Before, the view did not open.
#[test]
fn a_program_the_cache_cannot_keep_is_read_all_the_same() {
    let body = b"\0asm\x01\0\0\0 a program with no room to keep".to_vec();
    let code = blob_id(&body);
    let programs = crate::backend::dirs().cache.join("programs");
    let _ = std::fs::remove_dir_all(&programs);
    std::fs::create_dir_all(programs.parent().unwrap()).unwrap();
    std::fs::write(&programs, b"not a folder").unwrap();
    let node = FakeNode::new(Vec::new(), Vec::new(), vec![body.clone()]);
    let client = node.asked_of.client.clone().unwrap();
    let read = handle().block_on(crate::backend::blobs::kept_bytes(&client, &code));
    let _ = std::fs::remove_file(&programs);
    let (read, from) = read.unwrap();
    assert_eq!((&*read, from), (&body[..], "node"));
}

/// A program's code is streamed off the node into the cache as it lands,
/// never held whole: half of it is on the disk while the node still holds
/// the rest back, in a file of its own (another instance of the app landing
/// the same code never truncates it). It is kept only whole
/// and hashing to its id: other bytes, or fewer than the answer said,
/// leave nothing behind.
#[test]
fn a_program_is_streamed_into_the_cache_and_kept_only_whole() {
    use super::super::kernel::tests::{read_request, respond, waited};
    use std::io::Write as _;
    let body = vec![7; 64 << 10];
    let code = blob_id(&body);
    // the files `kept` is written beside, as they land
    let landing = |kept: &std::path::Path| {
        let name = abi::hex(code.digest());
        std::fs::read_dir(kept.parent().unwrap())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|file| {
                let file = file.file_name().to_string_lossy().into_owned();
                file.starts_with(&name) && file.ends_with(".partial")
            })
            .map(|file| file.metadata().unwrap().len())
            .collect::<Vec<_>>()
    };
    let answer = abi::encode(&Some(framed(&body)));
    let mut other = answer.clone();
    *other.last_mut().unwrap() ^= 1;
    let short = answer[..answer.len() - 3].to_vec();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client =
        crate::backend::RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
    let served = answer.clone();
    std::thread::spawn(move || {
        let mut streams = listener.incoming().flatten();
        let mut stream = streams.next().unwrap();
        read_request(&mut stream);
        let (half, rest) = served.split_at(served.len() / 2);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            served.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(half).unwrap();
        released.recv().unwrap();
        stream.write_all(rest).unwrap();
        for (mut stream, answer) in streams.zip([other, short]) {
            read_request(&mut stream);
            respond(&mut stream, "200 OK", &answer);
        }
    });
    // a test thread's files are its own: the reading thread says where
    let (path, kept) = std::sync::mpsc::channel();
    let read = {
        let client = client.clone();
        std::thread::spawn(move || {
            path.send(crate::backend::blobs::kept_path(&code)).unwrap();
            handle()
                .block_on(crate::backend::blobs::kept_bytes(&client, &code))
                .map(|(blob, from)| (blob.to_vec(), from))
        })
    };
    let there = kept.recv().unwrap();
    let half = (answer.len() / 2 - 5) as u64;
    waited(async {
        while (landing(&there).first()).is_none_or(|landed| *landed < half) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    release.send(()).unwrap();
    assert_eq!(read.join().unwrap().unwrap(), (body, "node"));
    assert!(there.exists() && landing(&there).is_empty());
    let kept = crate::backend::blobs::kept_path(&code);
    for bad in ["other bytes", "fewer bytes"] {
        use crate::backend::blobs::Fetch;
        let read = handle()
            .block_on(crate::backend::blobs::kept_bytes(&client, &code))
            .map(|(blob, from)| (blob.len(), from));
        let refused = match bad {
            "other bytes" => matches!(read, Err(Fetch::Corrupt)),
            _ => matches!(read, Err(Fetch::Unreadable(_))),
        };
        assert!(refused, "{bad}: {read:?}");
        assert!(
            !kept.exists() && landing(&kept).is_empty(),
            "{bad} left a file"
        );
    }
}

#[test]
fn a_started_view_is_listed_by_every_line_of_its_manifest() {
    let bytes = crate::runtime::view::declaring_for_test(&[
        ("name", "Whole"),
        ("description", "Says every line."),
        ("capabilities", "clock,"),
        ("icon", "icons/hammer.svg"),
        ("tint", "orange"),
        ("width", "1180"),
        ("group", "Monitor"),
        ("height", "780"),
        ("order", "3"),
        ("doorless", "1"),
    ]);
    let read = crate::runtime::manifest_of("", &bytes);
    let default = crate::runtime::Listing::default();
    assert!(read.doorless);
    assert_ne!((&read.group, &read.order), (&default.group, &default.order));
    assert_ne!(read.height, default.height);
    let started = View::started_for_test(&Network::new(), "listed-whole", &bytes);
    assert_eq!(Slot::Ready(Box::new(started)).listing(), Some(&read));
}

/// A pane that claims a seat compiled out of the blob the roster lists
/// starts that code once the loader holds it again, with nothing fetched
/// or compiled again. Here the node is gone and the blob is off the disk
/// by then, so a load that fetched would fail.
#[test]
fn a_claimed_seat_starts_the_code_it_compiled() {
    let view = view_declaring("Quick", "", Tint::None, "");
    let code = blob_id(&view);
    let listed = ::programs::View {
        name: "quick-view".into(),
        view: code,
    };
    let node = FakeNode::new(Vec::new(), vec![listed], vec![view]);
    let (roster, registry) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    let seat = lock(&registry)[&("quick-view", 0)].clone();
    wait_for_seat(&seat, |seat| !seat.slot.loading());
    let _ = std::fs::remove_file(
        crate::backend::dirs()
            .cache
            .join("programs")
            .join(abi::hex(code.digest())),
    );
    let gone = Connection {
        client: Some(crate::backend::RpcClient::new("http://127.0.0.1:9")),
        ..node.asked_of.clone()
    };
    let _alive = node.network.clone();
    drop(node);
    assert!(
        matches!(&lock(&seat).slot, Slot::Compiled(view) if view.held.is_none()),
        "the preload holds its code"
    );
    let claim = |instance| {
        let mut locked = lock(&seat);
        locked.instance = instance;
        Load {
            program: "quick-view",
            seat: seat.clone(),
            generation: locked.start(),
            asked_of: gone.clone(),
            code: Some((code, true)),
        }
    };
    queue(claim(7));
    start_parked(&seat, "quick-view");
    let started = match &lock(&seat).slot {
        Slot::Ready(view) => Some((view.listing.name.clone(), view.instance)),
        _ => None,
    };
    assert_eq!(
        started,
        Some((Phrase::as_is("Quick"), 7)),
        "the loader did not start the compiled view"
    );
}

#[test]
fn only_a_view_told_to_start_over_is_loaded_again_out_of_the_code_it_runs() {
    const PROGRAM: &str = "over-again";
    let view = view_declaring("Over again", "", Tint::None, "");
    let code = blob_id(&view);
    let listed = ::programs::View {
        name: PROGRAM.into(),
        view: code,
    };
    let node = FakeNode::new(Vec::new(), vec![listed], vec![view]);
    let network = node.network.clone();
    let read = || {
        handle().block_on(read_roster(
            node.asked_of.clone(),
            &network.roster,
            &network.seats,
        ))
    };
    read();
    let seat = lock(&network.seats)[&(PROGRAM, 0)].clone();
    wait_for_seat(&seat, |seat| !seat.slot.loading());
    let generation = {
        let mut locked = lock(&seat);
        locked.instance = 7;
        locked.start()
    };
    queue(Load {
        program: PROGRAM,
        seat: seat.clone(),
        generation,
        asked_of: node.asked_of.clone(),
        code: Some((code, true)),
    });
    start_parked(&seat, PROGRAM);
    assert_eq!(landed(&lock(&seat)), "ready");
    read();
    assert_eq!(
        lock(&seat).generation,
        generation,
        "a view nothing moved for was loaded again"
    );
    network.views_start_over();
    read();
    wait_for_seat(&seat, |seat| seat.swap.is_some());
    let locked = lock(&seat);
    let same = |view: &View| (locked.swap.as_ref()).is_some_and(|swap| view.runs(&swap.code.hash));
    assert!(
        matches!(&locked.slot, Slot::Ready(view) if same(view)),
        "the view did not stay up until its new instance comes"
    );
    let kept = crate::backend::dirs()
        .cache
        .join("programs")
        .join(abi::hex(code.digest()));
    let _ = std::fs::remove_file(&kept);
}

/// A pane that opens a program whose seat compiled out of the blob the
/// roster lists, and let its code go, has its view up once the loader
/// holds the code again and parks its start: `mounted` reads no code on
/// the claiming thread. The node is gone and the blob off the disk by
/// then, so a load that fetched would fail.
#[test]
fn a_pane_opens_its_compiled_view_through_the_loader() {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "opened-at-once";
    let view = view_declaring("At once", "", Tint::None, "");
    let code = blob_id(&view);
    let listed = ::programs::View {
        name: PROGRAM.into(),
        view: code,
    };
    let node = FakeNode::new(Vec::new(), vec![listed], vec![view]);
    let (roster, seats) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &seats));
    let seat = lock(&seats)[&(PROGRAM, 0)].clone();
    wait_for_seat(&seat, |seat| !seat.slot.loading());
    drop(node);
    let _ = std::fs::remove_file(
        crate::backend::dirs()
            .cache
            .join("programs")
            .join(abi::hex(code.digest())),
    );
    // the app's roster lists it, and its seat is the app's
    network
        .roster
        .list_for_test(crate::backend::views::Program {
            name: PROGRAM.into(),
            code,
            bare: true,
        });
    lock(&network.seats).insert((PROGRAM, 0), seat);
    let opened = mounted(&network, PROGRAM, 7101);
    start_parked(&opened, PROGRAM);
    let started = matches!(&lock(&opened).slot, Slot::Ready(view) if view.listing.name.english() == "At once");
    lock(&network.seats).remove(&(PROGRAM, 7101));
    network
        .roster
        .lock()
        .retain(|program| program.name != PROGRAM);
    assert!(started, "the loader did not start the compiled view");
}

/// A pane that lets its program go (a phone's Open closing it, a memory
/// warning): the seat is put back as the program's preloaded one, its view
/// stepped back to its compiled code, so the rail still lists the program
/// (not pending) and the next pane starts it with nothing loaded.
#[test]
fn a_seat_let_go_steps_back_to_its_code_and_stays_listed() {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "let-go";
    let view = view_declaring("Let go", "", Tint::None, "");
    let code = blob_id(&view);
    let listed = ::programs::View {
        name: PROGRAM.into(),
        view: code,
    };
    let node = FakeNode::new(Vec::new(), vec![listed], vec![view]);
    let (roster, seats) = (Roster::default(), Registry::default());
    handle().block_on(read_roster(node.asked_of.clone(), &roster, &seats));
    let seat = lock(&seats)[&(PROGRAM, 0)].clone();
    wait_for_seat(&seat, |seat| !seat.slot.loading());
    drop(node);
    network
        .roster
        .list_for_test(crate::backend::views::Program {
            name: PROGRAM.into(),
            code,
            bare: true,
        });
    lock(&network.seats).insert((PROGRAM, 0), seat);
    let opened = mounted(&network, PROGRAM, 7201);
    start_parked(&opened, PROGRAM);
    let started = matches!(&lock(&opened).slot, Slot::Ready(_));

    let_go(&network, PROGRAM, 7201);
    let back = lock(&network.seats).get(&(PROGRAM, 0)).cloned();
    let stepped = back.as_ref().map(|seat| {
        let locked = lock(seat);
        (
            matches!(&locked.slot, Slot::Compiled(code) if code.listing.name.english() == "Let go"),
            locked.instance,
        )
    });
    let row = network
        .rail(&network.roster)
        .into_iter()
        .find(|row| row.program == PROGRAM);
    lock(&network.seats).remove(&(PROGRAM, 0));
    network
        .roster
        .lock()
        .retain(|program| program.name != PROGRAM);
    assert!(started, "the pane's view was not up");
    assert!(
        back.is_some_and(|seat| Arc::ptr_eq(&seat, &opened)),
        "the seat was not put back as the preloaded one"
    );
    assert_eq!(stepped, Some((true, 0)), "not stepped back to its code");
    let row = row.expect("the program left the rail");
    assert_eq!(row.note, None, "the program let go reads as on its way");
}

/// Only a compiled seat out of the very blob a pane asks for is started as
/// it is; anything else is loaded.
#[test]
fn a_seat_is_startable_only_compiled_out_of_the_blob_asked_for() {
    let (one, other) = (blob_id(b"one"), blob_id(b"other"));
    let compiled = |blob| {
        Slot::Compiled(Box::new(ViewCode {
            blob,
            ..*ViewCode::for_test("View", "", 320)
        }))
    };
    assert!(compiled(Some(one)).startable(Some((one, false)), &None));
    assert!(
        !compiled(Some(one)).startable(Some((other, false)), &None),
        "another blob"
    );
    assert!(
        !compiled(Some(one)).startable(None, &None),
        "a blob the roster no longer lists"
    );
    assert!(
        !compiled(None).startable(None, &None),
        "the developer's override"
    );
    assert!(
        !compiled(None).startable(Some((one, false)), &None),
        "the developer's override"
    );
    assert!(
        !Slot::Loading.startable(Some((one, false)), &None),
        "not compiled yet"
    );
}

/// A pane that claims a seat preloaded only as far as compiled starts its
/// view: the seat leaves `Compiled` for a load of its own (with no node in
/// a test, a failure offering Retry), where its pane said "Loading" for good.
#[test]
fn a_pane_starts_the_view_its_seat_compiled() {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "claimed-compiled-seat";
    network
        .roster
        .list_for_test(crate::backend::views::Program {
            name: PROGRAM.into(),
            code: blob_id(PROGRAM.as_bytes()),
            bare: true,
        });
    let preloaded = Mounted::seat();
    lock(&preloaded).slot = Slot::Compiled(ViewCode::for_test("Claimed", "", 320));
    lock(&network.seats).insert((PROGRAM, 0), preloaded);
    let seat = mounted(&network, PROGRAM, 7001);
    wait_for_seat(&seat, |seat| matches!(seat.slot, Slot::Failed(..)));
    lock(&network.seats).remove(&(PROGRAM, 7001));
    network
        .roster
        .lock()
        .retain(|program| program.name != PROGRAM);
}

/// A pane that claims a seat compiled out of the code the roster lists
/// starts its view in that call: no loader's thread takes the load, whose
/// wake would reach a test's scheduler from outside it.
#[test]
fn a_test_seat_compiled_as_listed_starts_in_the_call_that_claims_it() {
    const PROGRAM: &str = "compiled-as-listed";
    let network = crate::runtime::Network::for_test(crate::runtime::Roster::listing(&[PROGRAM]));
    crate::runtime::seat_compiled_for_test(&network, PROGRAM, "Compiled", "");
    let seat = mounted(&network, PROGRAM, 7101);
    assert!(lock(&seat).to_start.is_some(), "a loader has its load");
    futures::executor::block_on(start_in(seat.clone(), PROGRAM));
    assert_eq!(landed(&lock(&seat)), "ready");
}

/// Another pane of a program that runs in one starts of the code that one runs, in the call that opens
/// it, also where it claims the seat a closed pane gave back, which holds its code no longer.
#[test]
fn another_pane_of_a_program_starts_of_the_code_it_runs() {
    const PROGRAM: &str = "compiled-runs-already";
    let network = crate::runtime::Network::for_test(crate::runtime::Roster::listing(&[PROGRAM]));
    crate::runtime::seat_compiled_for_test(&network, PROGRAM, "Compiled", "");
    let first = mounted(&network, PROGRAM, 7111);
    futures::executor::block_on(start_in(first.clone(), PROGRAM));
    assert_eq!(landed(&lock(&first)), "ready");
    let second = mounted(&network, PROGRAM, 7112);
    assert!(lock(&second).to_start.is_some(), "a loader has its load");

    let given_back = Mounted::seat();
    let mut code = ViewCode::listed_for_test("Compiled", "", 320);
    code.held = None;
    lock(&given_back).slot = Slot::Compiled(code);
    lock(&network.seats).insert((PROGRAM, 0), given_back);
    let third = mounted(&network, PROGRAM, 7113);
    assert!(lock(&third).to_start.is_some(), "a loader has its load");

    // panes nobody looked at since the program changed run what was there before
    for instance in 7114..7122 {
        let left = mounted(&network, PROGRAM, instance);
        futures::executor::block_on(start_in(left.clone(), PROGRAM));
        let mut left = lock(&left);
        let Slot::Ready(view) = &mut left.slot else {
            panic!("it starts of the code that is listed");
        };
        let code = view.code.as_mut().expect("its code");
        code.blob = Some(blob_id(b"the code before"));
    }
    let last = mounted(&network, PROGRAM, 7122);
    assert!(lock(&last).to_start.is_some(), "a loader has its load");
}

/// A pane that claims a seat while its preload is on the way: the preload
/// lands compiled, and the pane's own load starts the view.
#[test]
fn a_seat_claimed_during_its_preload_is_started() {
    let network = crate::runtime::Network::new();
    let seat = Mounted::seat();
    let generation = {
        let mut locked = lock(&seat);
        locked.instance = 7;
        locked.start()
    };
    let preload = Load {
        program: "claimed-during-preload",
        seat: seat.clone(),
        generation,
        asked_of: network.connection.lock().unwrap().clone(),
        code: None,
    };
    preload.land(|_, _| Ok(Loaded::Compiled(ViewCode::for_test("Claimed", "", 320))));
    wait_for_seat(&seat, |seat| matches!(seat.slot, Slot::Failed(..)));
}

/// A seat preloaded as compiled and reloading (a new deployment, a
/// reconnect) when a pane claims it: the pane's own load is the one the
/// seat waits for, and the stale reload, landing compiled, starts nothing.
/// Handing off on what the seat holds, it superseded the pane's load, and
/// the two loads leapfrogged with the pane on "Loading" for good.
#[test]
fn a_stale_preload_does_not_supersede_the_panes_load() {
    let network = crate::runtime::Network::new();
    let seat = Mounted::seat();
    lock(&seat).slot = Slot::Compiled(ViewCode::for_test("Stale", "", 320));
    let reload = lock(&seat).start();
    let pane = {
        let mut locked = lock(&seat);
        locked.instance = 7;
        locked.start()
    };
    Load {
        program: "stale-preload",
        seat: seat.clone(),
        generation: reload,
        asked_of: network.connection.lock().unwrap().clone(),
        code: None,
    }
    .land(|_, _| Ok(Loaded::Compiled(ViewCode::for_test("Stale", "", 320))));
    assert_eq!(
        lock(&seat).generation,
        pane,
        "the stale reload superseded the pane's own load"
    );
}

/// A claimed seat's load asked of a node the app has since left lands
/// nowhere, and starts nothing: the new node's roster read asks the seat
/// again. Handing off on what the seat holds, every follow-on load reused
/// the left node and was refused in turn, without end.
#[test]
fn a_load_from_a_node_the_app_left_starts_no_other() {
    let network = crate::runtime::Network::new();
    let seat = Mounted::seat();
    lock(&seat).slot = Slot::Compiled(ViewCode::for_test("Left", "", 320));
    let generation = {
        let mut locked = lock(&seat);
        locked.instance = 7;
        locked.start()
    };
    let held = network.connection.lock().unwrap().clone();
    let left = Connection {
        rev: held.rev.wrapping_add(1),
        ..held
    };
    Load {
        program: "left-node",
        seat: seat.clone(),
        generation,
        asked_of: left,
        code: None,
    }
    .land(|_, _| Ok(Loaded::Compiled(ViewCode::for_test("Left", "", 320))));
    assert_eq!(
        lock(&seat).generation,
        generation,
        "a load from a left node started another"
    );
}

/// A network of its own whose node is the fake one at `address`, its
/// status naming `name`.
fn network_at(address: std::net::SocketAddr, name: &str) -> Arc<crate::runtime::Network> {
    let network = crate::runtime::Network::new();
    let mut connection = lock(&network.connection);
    connection.client = Some(crate::backend::RpcClient::new(format!("http://{address}")));
    connection.network = name.into();
    connection.chain = crate::runtime::chain_named(name, &[0; 32]);
    drop(connection);
    network
}

fn network_asking(asked_of: &Connection) -> Arc<crate::runtime::Network> {
    let network = crate::runtime::Network::new();
    let mut connection = lock(&network.connection);
    let (rev, on) = (connection.rev, connection.on.clone());
    *connection = Connection {
        rev,
        on,
        ..asked_of.clone()
    };
    drop(connection);
    network
}

fn network_on_an_unasked_node() -> Arc<crate::runtime::Network> {
    let unasked = Connection {
        client: Some(crate::backend::RpcClient::new(
            "http://127.0.0.1:9".to_owned(),
        )),
        ..lock(&crate::runtime::Network::new().connection).clone()
    };
    network_asking(&unasked)
}

#[test]
fn a_pane_mounted_before_its_networks_roster_is_read_is_loaded_by_the_read() {
    const PROGRAM: &str = "seat-tests-mounted-before-read";
    let view = view_declaring("Before read", "", Tint::None, "");
    let listed = ::programs::View {
        name: PROGRAM.into(),
        view: blob_id(&view),
    };
    let node = FakeNode::new(Vec::new(), vec![listed], vec![view]);
    let network = network_asking(&node.asked_of);
    let seat = mounted(&network, PROGRAM, 7);
    assert_eq!(
        lock(&seat).generation,
        0,
        "a pane was loaded before its network's roster was read"
    );
    let asked_of = lock(&network.connection).clone();
    handle().block_on(read_roster(asked_of, &network.roster, &network.seats));
    wait_for_seat(&seat, |seat| {
        !matches!(
            seat.slot,
            Slot::Loading | Slot::Fetching { .. } | Slot::Read
        )
    });
    assert!(
        !matches!(lock(&seat).slot, Slot::Failed(..)),
        "{}",
        landed(&lock(&seat))
    );
}

#[test]
fn a_seat_claimed_mid_read_is_not_loaded_before_the_roster_is_read() {
    const PROGRAM: &str = "seat-tests-claimed-before-relist";
    let network = network_on_an_unasked_node();
    let preloaded = Mounted::seat();
    let generation = lock(&preloaded).start();
    lock(&preloaded).slot = Slot::Read;
    lock(&network.seats).insert((PROGRAM, 0), preloaded);
    let seat = mounted(&network, PROGRAM, 9);
    assert_eq!(
        lock(&seat).generation,
        generation,
        "a pane loaded its seat with no code before the roster was read"
    );
    assert!(lock(&seat).slot.loading(), "{}", landed(&lock(&seat)));
}

#[test]
fn a_view_the_read_roster_leaves_out_is_not_listed() {
    const PROGRAM: &str = "seat-tests-left-out";
    let network = network_on_an_unasked_node();
    network
        .roster
        .relist_from(&Roster::listing(&["seat-tests-listed-instead"]));
    let seat = mounted(&network, PROGRAM, 8);
    wait_for_seat(&seat, |seat| {
        matches!(seat.slot, Slot::Failed(Failure::NotListed(_)))
    });
}

#[test]
fn a_view_started_on_another_networks_seat_is_on_that_network() {
    let other = Network::new();
    let client = crate::backend::rpc_client("http://127.0.0.1:9");
    let asked_of = other.take(
        &client,
        &crate::backend::KeySeats::default().of("other#1", "other"),
        false,
    );
    let frame = wire::Frame {
        root: Some(wire::Node::empty()),
        ..Default::default()
    };
    let mut code = ViewCode::for_test("Other", "", 320);
    code.hash = crate::runtime::frames_code(&frame, 1, &frame);
    let seat = Mounted::seat();
    {
        let mut locked = lock(&seat);
        locked.instance = 7;
        let generation = locked.start();
        locked.to_start = Some(Box::new(Parked {
            code,
            shown: "other".into(),
            generation,
            asked_of,
            timing: LoadTiming::default(),
        }));
    }
    futures::executor::block_on(start_in(seat.clone(), "other-network-view"));
    let locked = lock(&seat);
    let view = match &locked.slot {
        Slot::Ready(view) => view,
        Slot::Failed(failure) => panic!("the view did not start: {failure}"),
        _ => panic!("the view did not start"),
    };
    assert_eq!(
        view.connection.chain, "other#1",
        "it is on the network in hand"
    );
    assert!(!view.connection.stale());
}

fn drawn_on(network: &Network) -> Box<View> {
    let mut view = crate::runtime::kernel::tests::view();
    view.connection = lock(&network.connection).clone();
    Box::new(view)
}

fn seat_of_goes_over() -> crate::backend::NetworkSeat {
    crate::backend::KeySeats::default().of("goes-over#1", "goes-over")
}

#[test]
fn a_connect_puts_a_drawn_view_on_it_before_the_node_said_what_it_runs() {
    let network = network_on_an_unasked_node();
    let seat = Mounted::seat();
    lock(&seat).slot = Slot::Ready(drawn_on(&network));
    lock(&network.seats).insert(("seat-tests-goes-over", 7), seat.clone());
    let answers_nothing = crate::backend::rpc_client("http://127.0.0.1:9");
    network
        .connected(&answers_nothing, &seat_of_goes_over(), false)
        .unwrap();
    let locked = lock(&seat);
    let Slot::Ready(view) = &locked.slot else {
        panic!("the view was taken off");
    };
    assert!(!view.connection.stale(), "all it asks is refused");
    assert_eq!(view.connection.chain, "goes-over#1");
}

#[test]
fn a_view_made_while_the_network_was_connected_again_takes_its_seat_on_the_new_connection() {
    let network = network_on_an_unasked_node();
    let (old, fresh) = (drawn_on(&network), drawn_on(&network));
    let alive = old.alive.clone();
    let mut slot = Slot::Ready(old);
    let again = crate::backend::rpc_client("http://127.0.0.1:9");
    network.take(&again, &seat_of_goes_over(), false);
    let seated = swapped(&mut slot, fresh, &alive).ok().unwrap();
    assert!(!seated.connection.stale(), "all it asks is refused");
}

#[test]
fn compiled_seats_cannot_cross_their_node_or_verification_source() {
    let code = blob_id(b"compiled-source");
    let client = crate::backend::RpcClient::new("http://same-node");
    let trusted = Arc::new(crate::backend::views::Components::new(
        client.clone(),
        "source-chain",
        false,
    ));
    let verified = Arc::new(crate::backend::views::Components::new(
        client,
        "source-chain",
        true,
    ));
    let other = Arc::new(crate::backend::views::Components::new(
        crate::backend::RpcClient::new("http://other-node"),
        "source-chain",
        false,
    ));
    let compiled = Slot::Compiled(Box::new(ViewCode {
        blob: Some(code),
        components: Some(trusted.clone()),
        ..*ViewCode::for_test("View", "", 320)
    }));
    assert!(compiled.startable(Some((code, false)), &Some(trusted)));
    assert!(!compiled.startable(Some((code, false)), &Some(verified)));
    assert!(!compiled.startable(Some((code, false)), &Some(other)));
    assert!(!compiled.startable(Some((code, false)), &None));
}

#[test]
fn only_a_view_the_node_was_asked_for_shows_fetching() {
    let network = crate::runtime::Network::new();
    let view = view_declaring("Fetched", "", Tint::None, "");
    let reads = [(true, "node"), (false, "node"), (false, "disk")];
    for (fetched, from) in reads {
        let seat = Mounted::seat();
        let generation = lock(&seat).start();
        if fetched {
            let asking = Slot::Fetching {
                received: 0,
                total: None,
            };
            lock(&seat).show(generation, asking);
        }
        let load = Load {
            program: "fetched-or-read",
            seat: seat.clone(),
            generation,
            asked_of: network.connection.lock().unwrap().clone(),
            code: None,
        };
        read_listing(
            &load,
            &mut LoadTiming::default(),
            Ok(Some((view.clone().into(), from))),
        );
        let locked = lock(&seat);
        assert_eq!(
            matches!(locked.slot, Slot::Fetching { .. }),
            fetched,
            "{fetched} {from}"
        );
        assert_eq!(
            matches!(locked.slot, Slot::Read),
            !fetched,
            "{fetched} {from}"
        );
    }
}

#[test]
fn a_swap_takes_the_seat_whatever_the_drawn_view_still_holds() {
    let mut old = crate::runtime::kernel::tests::view();
    old.pending.push(wire::Event::Resync);
    let alive = old.alive.clone();
    let mut slot = Slot::Ready(Box::new(old));
    let fresh = Box::new(crate::runtime::kernel::tests::view());
    assert!(swapped(&mut slot, fresh, &alive).is_ok());
}

#[test]
fn a_rename_re_keys_the_seat_and_leaves_one_seat_for_the_pane() {
    let node = FakeNode::new(
        vec![listed("owner/seat-renamed", "seat-renamed")],
        Vec::new(),
        Vec::new(),
    );
    let (roster, registry) = (Roster::default(), Registry::default());
    let seat = Mounted::seat();
    lock(&registry).insert(("seat-renamed", 7), seat.clone());
    let read = handle().block_on(read_roster(node.asked_of.clone(), &roster, &registry));
    assert!(read.is_some(), "the roster read did not land");
    let seats = lock(&registry);
    assert_eq!(seats.len(), 1, "one seat for the pane, not one per id");
    assert!(Arc::ptr_eq(&seats[&("owner/seat-renamed", 7)], &seat));
    assert!(
        !matches!(lock(&seat).slot, Slot::Empty),
        "the seat is not retired"
    );
}

#[test]
fn a_pane_opened_under_a_former_id_reaches_its_seat_under_the_current_id() {
    let network = Network::new();
    let renames = vec![("seat-reached".into(), "owner/seat-reached".into())];
    network.roster.renamed(renames);
    let seats = &network.seats;
    lock(seats).insert(("owner/seat-reached", 11), Mounted::seat());
    route_to(&network, "seat-reached", 11, "room".into());
    assert_eq!(
        take_route(&network, "owner/seat-reached", 11),
        Some("room".into())
    );
    let_go(&network, "seat-reached", 11);
    assert!(!lock(seats).contains_key(&("owner/seat-reached", 11)));
    assert!(
        !lock(seats)
            .keys()
            .any(|(program, _)| *program == "seat-reached")
    );
}
