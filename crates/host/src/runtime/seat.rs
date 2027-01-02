use super::left::LeftFor;
use super::*;
use ducktape_locale::Phrase;
use noded_client::words;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

pub(super) struct Mounted {
    pub(super) instance: u64,
    card: bool,
    /// Its code is this device's own to hand over ([`Network::given`]): no list of the network's
    /// programs loads it or retires it.
    pub(super) is_given: bool,
    pub(super) rev: u64,
    pub(super) slot: Slot,
    pub(super) props: Option<Props>,
    pub(super) generation: u64,
    pub(super) retry: Option<Retry>,
    pub(super) wake: tokio::sync::watch::Sender<()>,
    pub(super) swap: Option<Box<Parked>>,
    pub(super) to_start: Option<Box<Parked>>,
    pub(super) step: Option<Step>,
    pub(super) closed: Option<Closed>,
    pub(super) replacing: Option<(u64, Prep)>,
    pub(super) outdated: Option<Failure>,
    pub(super) put_by: Option<PutBy>,
    /// Where a closed pane's view, which goes on, is to leave its state now as well: it is the only copy of what was written.
    pub(super) leaves_meanwhile: Option<LeftFor>,
}

/// What a seat does with its drawn view across more than one turn: the view does not turn meanwhile, and `Mounted::closed` waits for the step's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Its replacement is made; `rekeyed_at` is the generation a key change moved the seat to meanwhile.
    Swapping { rekeyed_at: Option<u64> },
    /// Its snapshot is asked, to be kept.
    Keeping,
    /// Its dead instance is replaced by a new one of the same code.
    TakingUp,
    /// Its pane left: its state is asked, to be left on disk (`Mounted::leave_state`).
    Leaving,
}

/// Where a pane that stays open leaves its state while the app may end without a word (`Seat::put_by`).
pub(super) struct PutBy {
    pub(super) path: PathBuf,
    pub(super) asked: bool,
}

/// What a pane that closed during a step leaves to the step's end (`step_ended`).
#[derive(Default)]
pub(super) struct Closed {
    pub(super) state_goes_to: Option<LeftFor>,
    pub(super) seat_goes_back: Option<(Arc<Network>, &'static str)>,
}

/// A closed pane's view and where its state goes.
pub(super) struct Leaving {
    alive: Arc<()>,
    to: LeftFor,
}

pub(super) struct Parked {
    pub(super) code: Box<ViewCode>,
    pub(super) shown: String,
    pub(super) generation: u64,
    pub(super) asked_of: Connection,
    pub(super) timing: LoadTiming,
}

pub(super) struct Retry {
    pub(super) code: Option<[u8; 32]>,
}

impl Mounted {
    pub(super) fn seat() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            instance: 0,
            card: false,
            is_given: false,
            rev: 0,
            slot: Slot::Loading,
            props: None,
            generation: 0,
            retry: None,
            wake: tokio::sync::watch::Sender::new(()),
            swap: None,
            to_start: None,
            step: None,
            closed: None,
            replacing: None,
            outdated: None,
            put_by: None,
            leaves_meanwhile: None,
        }))
    }

    pub(super) fn says(
        &self,
        generation: u64,
        program: &'static str,
        asked_of: &Connection,
        code: Option<(abi::BlobId, bool)>,
        manifest: Option<&str>,
    ) -> bool {
        let network = asked_of.on.get();
        network
            .filter(|_| self.generation == generation)
            .is_some_and(|network| (network.faces).say(program, &asked_of.chain, code, manifest))
    }

    pub(super) fn show(&mut self, generation: u64, stage: Slot) {
        if self.generation != generation {
            return;
        }
        let far = Prep::of(&stage);
        if self.slot.loading() {
            let was = Prep::of(&self.slot);
            if far < was {
                return;
            }
            let goes_on = matches!(
                (&self.slot, &stage),
                (Slot::Fetching { .. }, Slot::Fetching { .. })
            );
            let moves_the_rail = !goes_on | (far != was);
            self.slot = stage;
            self.wake.send_replace(());
            if !moves_the_rail {
                return;
            }
        } else if let Some((replacing, prep)) = &mut self.replacing
            && *replacing == generation
            && far > *prep
        {
            *prep = far;
        } else {
            return;
        }
        rail_moved();
    }

    pub(super) fn prep(&self) -> Prep {
        match self.replacing {
            _ if self.slot.loading() => Prep::of(&self.slot),
            Some((generation, prep)) if generation == self.generation => prep,
            _ => Prep::Settled,
        }
    }

    fn waits_for_its_code(&self) -> bool {
        self.instance != 0 && Prep::of(&self.slot) == Prep::Reading
    }

    pub(super) fn reload_due(
        &self,
        same_code: bool,
        asked_of_this_node: bool,
        code: Option<[u8; 32]>,
    ) -> bool {
        match &self.retry {
            None => !(same_code && asked_of_this_node),
            Some(held_off) => held_off.code.is_none() || held_off.code != code,
        }
    }

    pub(super) fn is_acted_in(&self, alive: &Arc<()>) -> bool {
        match &self.slot {
            Slot::Ready(view) => {
                Arc::ptr_eq(&view.alive, alive) && view.has_an_act_only_it_can_answer()
            }
            _ => false,
        }
    }

    pub(super) fn hears_an_act(&self) {
        if self.step.is_some() {
            self.wake.send_replace(());
        }
    }

    pub(super) fn start_over(&mut self) {
        match &mut self.slot {
            Slot::Ready(view) => view.starts_over = true,
            Slot::Failed(_) => {
                self.slot = Slot::Loading;
                self.wake.send_replace(());
            }
            _ => return,
        }
        self.retry = Some(Retry { code: None });
    }

    /// Its network was connected again: the view drawn here asks there from now on. Which code it runs waits for the
    /// list.
    pub(super) fn goes_over(&mut self) {
        if let Slot::Ready(view) = &mut self.slot {
            view.goes_over();
        }
    }

    /// The network's programs could not be listed, so nothing says which code to load here.
    pub(super) fn list_unread(&mut self, failure: &Failure) {
        let shows_no_view = self.slot.loading() || matches!(self.slot, Slot::Failed(..));
        if shows_no_view && !self.is_given {
            self.slot = Slot::Failed(failure.clone());
            self.wake.send_replace(());
        }
    }

    /// The programs are listed at last: a seat that said why they were not loads.
    pub(super) fn listed(&mut self) {
        if matches!(self.slot, Slot::Failed(..)) {
            self.slot = Slot::Loading;
        }
    }

    fn wait_for_the_list(&mut self) {
        self.slot = Slot::Loading;
        self.retry = Some(Retry { code: None });
    }

    pub(super) fn is_waiting_for_the_list(&self) -> bool {
        self.slot.loading() && self.retry.is_some()
    }

    pub(super) fn load_failed(
        &mut self,
        program: &str,
        asked_for: Option<[u8; 32]>,
        Unloaded {
            hash: failed_on,
            failure,
        }: Unloaded,
    ) {
        tracing::warn!(
            target: "ducktape::app",
            program,
            reason = "program_view_unloadable",
            error = %failure,
            "program view not loaded"
        );
        self.retry = Some(Retry {
            code: failed_on.and(asked_for),
        });
        let Slot::Ready(view) = &self.slot else {
            self.slot = Slot::Failed(failure);
            return;
        };
        let drawn = view
            .code
            .as_ref()
            .and_then(|code| code.blob.as_ref())
            .map(code_digest);
        let a_newer_code_failed = match asked_for {
            Some(_) => asked_for != drawn,
            None => failed_on.is_some_and(|hash| !view.runs(&hash)),
        };
        if a_newer_code_failed {
            self.outdated = Some(failure);
        }
    }

    pub(super) fn start(&mut self) -> u64 {
        if self.slot.loading() {
            self.slot = Slot::Loading;
        }
        self.generation += 1;
        self.wake.send_replace(());
        self.generation
    }

    fn drawn_and_unfaulted(&self) -> Option<Arc<()>> {
        match &self.slot {
            Slot::Ready(view) if view.fault.is_none() => Some(view.alive.clone()),
            _ => None,
        }
    }

    /// Whatever wanted the seat is gone (its pane closed, its network was let go): what runs for it hears it and ends, whatever the view does.
    pub(super) fn leave(&mut self) {
        if let Slot::Ready(view) = &mut self.slot {
            view.stop();
        }
        self.instance = 0;
        self.card = false;
        self.generation += 1;
        self.swap = None;
        self.to_start = None;
        self.wake.send_replace(());
    }

    /// The pane closed: its drawn view's state goes to `path`, now for `leave_in` to carry out, or as the step that runs
    /// ends. The seat holds this from the close on, so giving it back waits for the state.
    pub(super) fn leave_state(&mut self, to: LeftFor) -> Option<Leaving> {
        if self.step.is_some() {
            self.closed.get_or_insert_default().state_goes_to = Some(to);
            self.wake.send_replace(());
            return None;
        }
        let alive = self.drawn_and_unfaulted()?;
        self.step = Some(Step::Leaving);
        Some(Leaving { alive, to })
    }

    /// A seat that was left, stepped back to its listing and code for the next pane; whether it has any.
    fn step_back(&mut self) -> bool {
        match &mut self.slot {
            Slot::Ready(view) => match view.code.take() {
                Some(code) => self.slot = Slot::Compiled(code.unheld()),
                None => return false,
            },
            Slot::Compiled(code) => code.let_go(),
            Slot::Faced => {}
            _ => return false,
        }
        true
    }

    fn starts_again(&mut self) {
        let Slot::Ready(view) = &mut self.slot else {
            return;
        };
        let Some(code) = view.code.take() else {
            return;
        };
        self.leave();
        self.slot = Slot::Compiled(code);
    }

    pub(super) fn retire(&mut self) {
        if self.is_given {
            return;
        }
        self.generation += 1;
        self.slot = Slot::Empty;
        self.wake.send_replace(());
    }

    pub(super) fn rekey(&mut self, props: &Props) -> bool {
        if !rekeyed(self.props.as_ref(), Some(props)) {
            return false;
        }
        self.props = Some(props.clone());
        let Slot::Ready(view) = &mut self.slot else {
            return false;
        };
        let running = view.connection.clone();
        let restart = match self.swap.take() {
            Some(pending) => Some((pending.code, pending.shown, pending.asked_of)),
            None => view
                .restart_code()
                .map(|(code, shown)| (code, shown, running)),
        };
        self.generation += 1;
        if let Some(Step::Swapping { rekeyed_at }) = &mut self.step {
            *rekeyed_at = Some(self.generation);
        }
        self.to_start = None;
        self.wake.send_replace(());
        let Some((code, shown, asked_of)) = restart else {
            let why = phrase!(seated_key_changed_and_this);
            self.slot = Slot::Failed(Failure::Refused(why));
            return true;
        };
        self.slot = Slot::Compiled(code.clone());
        self.to_start = Some(Box::new(Parked {
            code,
            shown,
            generation: self.generation,
            asked_of,
            timing: LoadTiming::default(),
        }));
        true
    }
}

fn signer(props: Option<&Props>) -> Option<&str> {
    props
        .map(|props| props.session().signer.as_str())
        .filter(|signer| !signer.is_empty())
}

pub(super) fn rekeyed(was: Option<&Props>, now: Option<&Props>) -> bool {
    signer(was).is_some_and(|was| signer(now) != Some(was))
}

#[cfg(test)]
mod rekey_tests {
    use super::*;

    fn session(signer: &str) -> Props {
        props(true, "dev", signer, None, "")
    }

    #[test]
    fn only_a_move_off_a_seated_key_restarts() {
        let (a, b, none) = (session("aa"), session("bb"), session(""));
        assert!(!rekeyed(None, Some(&a)));
        assert!(!rekeyed(Some(&none), Some(&a)));
        assert!(!rekeyed(Some(&a), Some(&a)));
        assert!(rekeyed(Some(&a), Some(&b)));
        assert!(rekeyed(Some(&a), Some(&none)));
        assert!(rekeyed(Some(&a), None));
    }

    #[test]
    fn a_seat_its_pane_left_keeps_its_listing_and_lets_its_code_go() {
        let mut view = crate::runtime::kernel::tests::view();
        let code = ViewCode::for_test("Telegram", "", 480);
        let module = Arc::downgrade(code.held.as_ref().expect("a running view holds its code"));
        view.code = Some(code);
        let seat = Mounted::seat();
        let mut locked = lock(&seat);
        locked.slot = Slot::Ready(Box::new(view));
        assert!(locked.step_back());
        let Slot::Compiled(listed) = &locked.slot else {
            panic!("the seat kept no listing");
        };
        assert_eq!(listed.listing.name, Phrase::as_is("Telegram"));
        assert!(listed.held.is_none());
        assert!(
            module.upgrade().is_none(),
            "the compiled code is still held"
        );
    }

    #[test]
    fn a_seat_its_pane_left_before_its_start_lets_its_code_go() {
        let code = ViewCode::for_test("Telegram", "", 480);
        let module = Arc::downgrade(code.held.as_ref().expect("a claimed seat holds its code"));
        let seat = Mounted::seat();
        let mut locked = lock(&seat);
        locked.slot = Slot::Compiled(code);
        assert!(locked.step_back());
        let Slot::Compiled(listed) = &locked.slot else {
            panic!("the seat kept no listing");
        };
        assert!(listed.held.is_none());
        assert!(
            module.upgrade().is_none(),
            "the compiled code is still held"
        );
    }

    #[test]
    fn code_no_one_holds_is_not_started_in_place() {
        let blob = ::abi::BlobId::Sha256([7; 32]);
        let mut code = ViewCode::for_test("Telegram", "", 480);
        code.blob = Some(blob);
        let held = Slot::Compiled(code.clone());
        assert!(held.startable(Some((blob, false)), &None));
        let unheld = Slot::Compiled(code.unheld());
        assert!(!unheld.startable(Some((blob, false)), &None));
    }

    #[test]
    fn a_key_change_restarts_from_the_update_waiting_to_swap_in() {
        let mut view = crate::runtime::kernel::tests::view();
        view.code = Some(ViewCode::for_test("Telegram", "", 480));
        let asked_of = view.connection.clone();
        let mut update = ViewCode::for_test("Telegram v2", "", 480);
        update.hash = [2; 32];
        let seat = Mounted::seat();
        let mut locked = lock(&seat);
        locked.props = Some(session("aa"));
        locked.slot = Slot::Ready(Box::new(view));
        locked.swap = Some(Box::new(Parked {
            code: update,
            shown: "telegram view @ 020202020202".into(),
            generation: locked.generation,
            asked_of,
            timing: LoadTiming::default(),
        }));
        assert!(locked.rekey(&session("bb")));
        assert!(locked.swap.is_none());
        assert!(matches!(&locked.slot, Slot::Compiled(code) if code.hash == [2; 32]));
        let parked = locked.to_start.as_ref().expect("its start is parked");
        assert_eq!(parked.code.hash, [2; 32], "the old code started again");
        assert_eq!(parked.generation, locked.generation);
    }
}

pub(super) enum Slot {
    Loading,
    Fetching { received: u64, total: Option<u64> },
    Read,
    Faced,
    Listed,
    Compiling,
    Compiled(Box<ViewCode>),
    Ready(Box<View>),
    Empty,
    Failed(Failure),
}

impl From<crate::backend::blobs::Arrived> for Slot {
    fn from(now: crate::backend::blobs::Arrived) -> Self {
        Slot::Fetching {
            received: now.received,
            total: now.total,
        }
    }
}

#[derive(Clone)]
pub(super) struct ViewCode {
    pub(super) runner: Arc<dyn ViewRunner>,
    pub(super) blob: Option<abi::BlobId>,
    pub(super) components: Option<Arc<crate::backend::views::Components>>,
    pub(super) hash: [u8; 32],
    pub(super) held: Option<Arc<dyn std::any::Any + Send + Sync>>,
    pub(super) listing: Listing,
    pub(super) from_file: Option<PathBuf>,
}

#[cfg(any(test, feature = "test-support"))]
impl ViewCode {
    pub(super) fn listed_for_test(name: &str, icon: &str, min_width: u32) -> Box<Self> {
        let empty = wire::Frame {
            root: Some(wire::Node::empty()),
            ..Default::default()
        };
        Box::new(ViewCode {
            blob: Some(super::roster::LISTED_FOR_TEST),
            hash: super::frames_code(&empty, 1, &empty),
            ..*Self::for_test(name, icon, min_width)
        })
    }

    pub(super) fn for_test(name: &str, icon: &str, min_width: u32) -> Box<Self> {
        Box::new(ViewCode {
            runner: crate::contract::runner().clone(),
            blob: None,
            components: None,
            hash: [0; 32],
            held: Some(Arc::new(())),
            listing: Listing {
                name: Phrase::as_is(name.to_owned()),
                icon: icon.into(),
                min_width,
                wire: view_wire::WIRE_LEVEL.to_string(),
                ..Default::default()
            },
            from_file: None,
        })
    }
}

impl ViewCode {
    pub(super) fn unheld(mut self: Box<Self>) -> Box<Self> {
        self.let_go();
        self
    }

    fn let_go(&mut self) {
        if self.runner.holds_again() {
            self.held = None;
        }
    }
}

impl Slot {
    pub(super) fn startable(
        &self,
        code: Option<(abi::BlobId, bool)>,
        components: &Option<Arc<crate::backend::views::Components>>,
    ) -> bool {
        let Slot::Compiled(view) = self else {
            return false;
        };
        let same_blob = view.blob.is_some() && view.blob == code.map(|(blob, _)| blob);
        let same_source = match (&view.components, components) {
            (Some(held), Some(asked)) => Arc::ptr_eq(held, asked),
            (None, None) => true,
            _ => false,
        };
        let code_held = view.held.is_some();
        code_held && same_blob && same_source
    }

    pub(super) fn loading(&self) -> bool {
        matches!(
            self,
            Slot::Loading | Slot::Fetching { .. } | Slot::Read | Slot::Listed | Slot::Compiling
        )
    }

    pub(super) fn listing(&self) -> Option<&Listing> {
        match self {
            Slot::Compiled(code) => Some(&code.listing),
            Slot::Ready(view) => Some(&view.listing),
            _ => None,
        }
    }
}

/// Why a seat has no view: the tab says its title, what comes next (`said`) and, where nothing else brings it, Try again.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// The node could not be asked: the transport's own words, which the log keeps.
    Unreachable(Phrase),
    /// The node answered, and does not hold the bytes (yet).
    NotHeld,
    /// The bytes do not hash to the code the programs role names.
    HashMismatch(Phrase),
    /// This network's programs role does not list the view.
    NotListed(Phrase),
    /// The view trapped.
    Trapped(Box<Stopped>),
    /// Bytes this build does not run as a view, a load overtaken, or a
    /// loader that stopped.
    Refused(Phrase),
    /// A view built at a later wire level than this app's stopped: the
    /// reason says what failed, where, and both levels.
    Wire(Box<Stopped>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    pub reason: Phrase,
    pub vm_dump: String,
    pub(crate) stop: ScreenStop,
    /// The code it ran, where whoever makes it can mend it: a view made for a later app has nothing to mend.
    pub code: Option<abi::BlobId>,
}

impl Failure {
    pub(super) fn title(&self) -> Phrase {
        match self {
            Failure::Unreachable(_) => crate::sentences::couldnt_open_this_yet,
            Failure::NotHeld => crate::sentences::node_does_not_have_this,
            Failure::HashMismatch(_) => crate::sentences::what_arrived_is_not_what,
            Failure::NotListed(_) => crate::sentences::this_network_does_not_list,
            Failure::Trapped(_) => crate::sentences::this_screen_stopped,
            Failure::Refused(_) => crate::sentences::this_screen_could_not_be,
            Failure::Wire(_) => crate::sentences::this_screen_was_made_for,
        }
    }

    /// What the tab says under the title: what comes next, or the load's own sentence.
    pub(super) fn said(&self) -> Phrase {
        match self {
            Failure::Unreachable(_) => phrase!(it_opens_by_itself_once),
            Failure::NotHeld => phrase!(try_again_in_moment),
            Failure::HashMismatch(why) | Failure::NotListed(why) | Failure::Refused(why) => {
                why.clone()
            }
            Failure::Trapped(stopped) | Failure::Wire(stopped) => stopped.reason.clone(),
        }
    }

    /// Whether the next block asks for the view again (`Roster::asks_at_the_next_block`), so nobody has to.
    pub(super) fn asks_again_by_itself(&self) -> bool {
        matches!(self, Failure::Unreachable(_))
    }
}

impl Failure {
    pub(super) fn of(error: crate::backend::blobs::Fetch) -> Failure {
        use crate::backend::blobs::Fetch;
        let said = error.said();
        match error {
            Fetch::Unreachable(why) => Failure::Unreachable(why),
            Fetch::NotHeld => Failure::NotHeld,
            Fetch::Corrupt | Fetch::Collision(_) => Failure::HashMismatch(said),
            Fetch::Refused(_) | Fetch::Unsigned(_) | Fetch::Unreadable(_) => Failure::Refused(said),
        }
    }

    pub(super) fn left() -> Failure {
        Failure::Refused(phrase!(screen_closed_while_its_new))
    }

    pub(super) fn changed() -> Failure {
        Failure::Refused(phrase!(screen_changed_while_its_new))
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Unreachable(why)
            | Failure::HashMismatch(why)
            | Failure::NotListed(why)
            | Failure::Refused(why) => formatter.write_str(&why.english()),
            Failure::Trapped(stopped) | Failure::Wire(stopped) => {
                formatter.write_str(&stopped.reason.english())
            }
            Failure::NotHeld => formatter.write_str("the node does not have it yet"),
        }
    }
}

pub(super) type Registry = Mutex<HashMap<(&'static str, u64), Arc<Mutex<Mounted>>>>;

pub(super) fn let_go(network: &Arc<Network>, program: &'static str, instance: u64) {
    let (program, seat) = {
        let mut registry = lock(&network.seats);
        let program = current_id(network, program);
        let Some(seat) = registry.remove(&(program, instance)) else {
            return;
        };
        (program, seat)
    };
    put_back(network, program, &seat);
}

fn put_back(network: &Arc<Network>, program: &'static str, seat: &Arc<Mutex<Mounted>>) {
    let mut registry = lock(&network.seats);
    let program = current_id(network, program);
    let mut left = lock(seat);
    left.leave();
    if left.step.is_some() {
        left.closed.get_or_insert_default().seat_goes_back = Some((network.clone(), program));
        return;
    }
    let spare = !registry.contains_key(&(program, 0)) && left.step_back();
    drop(left);
    if spare {
        registry.insert((program, 0), seat.clone());
    }
    drop(registry);
    rail_moved();
}

async fn step_ended(mounted: Arc<Mutex<Mounted>>) {
    loop {
        let (closed, leaving) = {
            let mut locked = lock(&mounted);
            locked.step = None;
            let mut closed = locked.closed.take().unwrap_or_default();
            let leaving = (closed.state_goes_to.take()).and_then(|to| locked.leave_state(to));
            if leaving.is_some() {
                locked.closed = Some(std::mem::take(&mut closed));
            }
            locked.wake.send_replace(());
            (closed, leaving)
        };
        let Some(leaving) = leaving else {
            if let Some((network, program)) = closed.seat_goes_back {
                put_back(&network, program, &mounted);
            }
            return;
        };
        left_at(&mounted, leaving).await;
    }
}

pub(super) fn hold_code(mounted: &Arc<Mutex<Mounted>>) {
    let unheld = match &lock(mounted).slot {
        Slot::Compiled(view) if view.held.is_none() => Some((view.runner.clone(), view.hash)),
        _ => None,
    };
    let Some((runner, hash)) = unheld else {
        return;
    };
    let Some(hold) = runner.held(hash, View::view_bytes()) else {
        return;
    };
    let mut locked = lock(mounted);
    let Slot::Compiled(view) = &mut locked.slot else {
        return;
    };
    if view.hash == hash {
        view.held = Some(hold);
    }
}

#[cfg(test)]
pub(super) fn mounted(
    network: &Network,
    program: &'static str,
    instance: u64,
) -> Arc<Mutex<Mounted>> {
    mount(network, program, instance, false)
}

fn mount(
    network: &Network,
    program: &'static str,
    instance: u64,
    card: bool,
) -> Arc<Mutex<Mounted>> {
    let snapshot = lock(&network.connection).clone();
    let session = network.props.borrow().clone();
    let mut registry = lock(&network.seats);
    let program = current_id(network, program);
    let is_given = network.given(program).is_some();
    let a_state_waits = !card && super::left::waits(&snapshot, program, instance, &session);
    let listing = network.roster.program_listing(program);
    let code = listing.code();
    let components = snapshot.components.clone();
    let running = code_running(&registry, program, |running| {
        running.startable(code, &components)
    });
    let seat = registry.remove(&(program, 0)).unwrap_or_else(Mounted::seat);
    registry.insert((program, instance), seat.clone());
    if instance != 0 {
        seat_opened(network, program, instance);
    }
    let mut locked = lock(&seat);
    if a_state_waits && locked.step.is_none() {
        locked.starts_again();
    }
    if locked.instance != instance {
        locked.instance = instance;
        locked.wake.send_replace(());
    }
    locked.card = card;
    locked.is_given = is_given;
    if let Slot::Ready(view) = &mut locked.slot {
        view.placed_in(instance);
    }
    if let super::roster::ProgramListing::Unread(failure) = &listing {
        locked.list_unread(failure);
    }
    let first = locked.generation == 0;
    let here = code_is_here(network, program);
    let roster_answered = listing.read() || here;
    let asked = snapshot.client.is_some() && listing.read() || here;
    let failed_before_it_was_opened = asked && matches!(locked.slot, Slot::Failed(..));
    if failed_before_it_was_opened {
        locked.slot = Slot::Loading;
        locked.retry = None;
    }
    let waits_for_code =
        locked.slot.loading() || matches!(locked.slot, Slot::Compiled(_) | Slot::Faced);
    if let Some(running) = running.filter(|_| waits_for_code && roster_answered) {
        locked.slot = running;
    }
    let ready_to_load = matches!(locked.slot, Slot::Compiled(_) | Slot::Faced);
    let reading = !first
        && matches!(
            locked.slot,
            Slot::Loading | Slot::Fetching { .. } | Slot::Read
        );
    let load = (first && asked || roster_answered && (ready_to_load || reading)).then(|| {
        locked.rev = snapshot.rev;
        Load {
            program,
            seat: seat.clone(),
            generation: locked.start(),
            asked_of: snapshot,
            code,
        }
    });
    drop(locked);
    drop(registry);
    if instance != 0 && !is_given {
        network.opens(program);
    }
    if failed_before_it_was_opened {
        network.roster.asks_at_the_next_block();
    }
    let here = lock(&seat).slot.startable(code, &components);
    match load {
        Some(load) if here => load.land(|load, timing| {
            View::start(load.program, load.code, &load.seat, &load.asked_of, timing)
        }),
        Some(load) => queue(load),
        None => a_loader_takes_the_waiting_load_of(&seat),
    }
    rail_moved();
    seat
}

/// The code that `is_wanted` of all that panes of `program` run now: one nobody looked at since the
/// program changed runs what was there before. It is held in memory, so another pane starts of it here
/// and now, with nothing read or compiled, and no loader's thread has to take it up again.
fn code_running(
    registry: &HashMap<(&'static str, u64), Arc<Mutex<Mounted>>>,
    program: &'static str,
    is_wanted: impl Fn(&Slot) -> bool,
) -> Option<Slot> {
    let mut panes = registry.iter().filter(|((of, _), _)| *of == program);
    panes.find_map(|(_, seat)| {
        // one whose turn this is asked in waits for nobody
        let locked = seat.try_lock().ok()?;
        let code = match &locked.slot {
            Slot::Ready(view) if view.fault.is_none() => view.code.clone()?,
            _ => return None,
        };
        Some(Slot::Compiled(code)).filter(&is_wanted)
    })
}

/// Whether `program`'s code is this device's own to hand over, asked of no node.
fn code_is_here(network: &Network, program: &str) -> bool {
    network.given(program).is_some() || view_override(program).is_some()
}

/// `code` is what `program` runs on `network` from now on, handed over by this device: a seat that
/// draws other code of it takes this in its place, as it does what a network deploys.
fn give(
    network: &Arc<Network>,
    program: &'static str,
    instance: u64,
    code: crate::backend::blobs::Blob,
) {
    network.give(program, code);
    retry(network, program, instance);
}

/// Try again, as a failed or stopped tab offers it: the seat's view is asked for
/// again now, under a new generation, past any hold-off a block's retries
/// left. A failure goes back to loading, and a stopped view gives up its
/// seat, so what lands is a fresh instance rather than a swap against it.
/// The next block asks for whatever else did not come.
pub fn retry(network: &Arc<Network>, program: &'static str, instance: u64) {
    let registry = lock(&network.seats);
    let program = current_id(network, program);
    let Some(seat) = registry.get(&(program, instance)).cloned() else {
        return;
    };
    let snapshot = lock(&network.connection).clone();
    let listing = network.roster.program_listing(program);
    let mut locked = lock(&seat);
    let stopped = matches!(&locked.slot, Slot::Ready(view) if view.fault.is_some());
    if stopped || matches!(locked.slot, Slot::Failed(..)) {
        reopen_place(network, program, instance, Restart::Fresh);
        locked.slot = Slot::Loading;
    }
    locked.retry = None;
    let generation = locked.start();
    locked.wake.send_replace(());
    drop(locked);
    drop(registry);
    rail_moved();
    let answered = listing.read() || code_is_here(network, program);
    if snapshot.client.is_some() && !answered {
        network.deployments_checked();
        return;
    }
    network.roster.asks_at_the_next_block();
    queue(Load {
        program,
        seat,
        generation,
        asked_of: snapshot,
        code: listing.code(),
    });
}

pub(super) struct Load {
    pub(super) program: &'static str,
    pub(super) seat: Arc<Mutex<Mounted>>,
    pub(super) generation: u64,
    pub(super) asked_of: Connection,
    pub(super) code: Option<(abi::BlobId, bool)>,
}

struct Loaders {
    waiting: VecDeque<Load>,
    running: usize,
    one_runs_for_no_pane: bool,
    awaited: Vec<Arc<Network>>,
}

static LOADING: Mutex<Loaders> = Mutex::new(Loaders {
    waiting: VecDeque::new(),
    running: 0,
    one_runs_for_no_pane: false,
    awaited: Vec::new(),
});

pub(super) fn queue(load: Load) {
    // A test's scheduler belongs to its thread, so code handed over there loads in place.
    #[cfg(any(test, feature = "test-support"))]
    if (load.asked_of.on.get()).is_some_and(|on| on.given(load.program).is_some()) {
        let (loaded, timing) = futures::executor::block_on(load.loaded(&AtomicBool::new(false)));
        return load.settle(loaded, timing);
    }
    let claimed = lock(&load.seat).instance != 0;
    let mut loaders = lock(&LOADING);
    match claimed {
        true => loaders.waiting.push_front(load),
        false => loaders.waiting.push_back(load),
    }
    let no_loader_would_take_it = claimed || loaders.running == 0;
    if no_loader_would_take_it && loaders.next().is_some() {
        start_a_loader(loaders);
    }
}

fn a_loader_takes_the_waiting_load_of(seat: &Arc<Mutex<Mounted>>) {
    let loaders = lock(&LOADING);
    let its_load_waits = (loaders.waiting.iter()).any(|load| Arc::ptr_eq(&load.seat, seat));
    if its_load_waits {
        start_a_loader(loaders);
    }
}

fn start_a_loader(mut loaders: std::sync::MutexGuard<'_, Loaders>) {
    if loaders.running >= super::loaders() {
        return;
    }
    loaders.running += 1;
    drop(loaders);
    let spawned = rt::task::worker("view-loader", async {
        let mut ran_for_no_pane = false;
        while let Some((load, for_no_pane)) = next_load(ran_for_no_pane) {
            let waiting = load.until_it_waits_for_code().await;
            ran_for_no_pane = for_no_pane && waiting.is_none();
            if let Some(waiting) = waiting {
                drop(rt::task::spawn(async move {
                    waiting.await;
                    if for_no_pane {
                        the_one_for_no_pane_ended();
                    }
                }));
            }
        }
    });
    let Err(error) = spawned else {
        return;
    };
    let mut loaders = lock(&LOADING);
    loaders.running -= 1;
    let stranded = match loaders.running {
        0 => std::mem::take(&mut loaders.waiting),
        _ => VecDeque::new(),
    };
    drop(loaders);
    tracing::warn!(
        target: "ducktape::app",
        reason = "loader_unavailable",
        error = %error,
        "no thread to load a view on"
    );
    for load in stranded {
        let failure = Failure::Refused(phrase!(no_thread_to_load_view, why = words::own(&error)));
        load.land(|_, _| {
            Err(Unloaded {
                hash: None,
                failure,
            })
        });
    }
}

fn next_load(ran_for_no_pane: bool) -> Option<(Load, bool)> {
    let mut loaders = lock(&LOADING);
    if ran_for_no_pane {
        loaders.one_runs_for_no_pane = false;
    }
    let next = loaders.next();
    let load = next.and_then(|(at, for_no_pane)| Some((loaders.waiting.remove(at)?, for_no_pane)));
    match &load {
        Some((_, for_no_pane)) => loaders.one_runs_for_no_pane |= *for_no_pane,
        None => loaders.running -= 1,
    }
    load
}

fn the_one_for_no_pane_ended() {
    let mut loaders = lock(&LOADING);
    loaders.one_runs_for_no_pane = false;
    what_waits_goes_on(loaders);
}

fn what_waits_goes_on(loaders: std::sync::MutexGuard<'_, Loaders>) {
    if loaders.next().is_some() {
        start_a_loader(loaders);
    }
}

impl Loaders {
    /// Which load is next, and whether it is for no pane: the first a pane claimed, else, one at a time, one for no pane.
    fn next(&self) -> Option<(usize, bool)> {
        let is_claimed = |load: &Load| lock(&load.seat).instance != 0;
        let claimed = self.waiting.iter().position(is_claimed);
        if claimed.is_some() || self.one_runs_for_no_pane {
            return claimed.map(|at| (at, false));
        }
        let may_go = |load: &Load| !self.lets_a_pane_come(load);
        (self.waiting.iter().position(may_go)).map(|at| (at, true))
    }

    #[cfg(not(any(test, feature = "test-support")))]
    fn lets_a_pane_come(&self, _load: &Load) -> bool {
        !self.awaited.is_empty()
    }

    /// These loaders serve every test that runs beside this one: a pane of one holds back no load of another's.
    #[cfg(any(test, feature = "test-support"))]
    fn lets_a_pane_come(&self, load: &Load) -> bool {
        (self.awaited.iter()).any(|network| load.asked_of.on.is(network))
    }
}

enum Read {
    View(String),
    Face(String),
    None,
    Failed(Failure),
    Loader,
}

impl Read {
    fn says(&self) -> Option<Option<&str>> {
        match self {
            Read::View(manifest) | Read::Face(manifest) => Some(Some(manifest)),
            Read::None => Some(None),
            Read::Failed(_) | Read::Loader => None,
        }
    }
}

pub(super) fn read_ahead(mut loads: Vec<Load>) {
    if loads.is_empty() {
        return;
    }
    loads.sort_by_key(|load| lock(&load.seat).instance == 0);
    let asked_of = loads[0].asked_of.clone();
    let network = asked_of.on.get();
    drop(rt::task::spawn(async move {
        let began = Instant::now();
        let shown_and_queued = |read: Vec<(Load, Read, LoadTiming)>| {
            let mut prepare = Vec::new();
            let mut faces_moved = false;
            {
                let _rail = network.as_ref().map(|network| lock(&network.seats));
                for (load, read, timing) in read {
                    if lock(&load.seat).generation != load.generation {
                        continue;
                    }
                    if let Some(manifest) = read.says() {
                        faces_moved |= load.says(manifest);
                    }
                    match read {
                        Read::View(_) => {
                            lock(&load.seat).show(load.generation, Slot::Listed);
                            prepare.push(load);
                        }
                        Read::Loader => prepare.push(load),
                        Read::Face(_) => load.land(move |_, landed| {
                            *landed = timing;
                            Ok(Loaded::Faced)
                        }),
                        Read::None => load.land(move |_, landed| {
                            *landed = timing;
                            Ok(Loaded::Empty)
                        }),
                        Read::Failed(failure) => load.land(move |_, landed| {
                            *landed = timing;
                            Err(Unloaded {
                                hash: None,
                                failure,
                            })
                        }),
                    }
                }
            }
            if let Some(network) = network.as_ref().filter(|_| faces_moved) {
                network.faces.keep(&asked_of);
            }
            let views = prepare.len();
            for load in prepare {
                queue(load);
            }
            views
        };
        let (mut programs, mut from_node, mut views) = (0usize, 0usize, 0usize);
        let mut of_no_pane = Vec::new();
        read_every(loads, |load, read, timing| {
            programs += 1;
            from_node += usize::from(timing.blob == "node");
            let a_pane_holds_it = lock(&load.seat).instance != 0;
            match a_pane_holds_it {
                true => views += shown_and_queued(vec![(load, read, timing)]),
                false => of_no_pane.push((load, read, timing)),
            }
        })
        .await;
        views += shown_and_queued(of_no_pane);
        tracing::info!(
            target: "ducktape::perf",
            programs,
            from_node,
            views,
            read_ms = began.elapsed().as_millis(),
            "view_read"
        );
    }));
}

enum Source {
    Read(Read),
    Node {
        code: abi::BlobId,
        bare: bool,
        client: crate::backend::RpcClient,
    },
}

type ViewBytes =
    Result<Option<(crate::backend::blobs::Blob, &'static str)>, crate::backend::blobs::Fetch>;

async fn read_every(loads: Vec<Load>, mut each: impl FnMut(Load, Read, LoadTiming)) {
    use crate::backend::blobs::{Arrived, kept_bytes_each};
    use crate::backend::views::{Component, view_in, view_of};
    let mut asked = Vec::new();
    for load in loads {
        let mut timing = LoadTiming::default();
        match caught(&load, &mut timing, read_source) {
            Ok(Source::Read(done)) => each(load, done, timing),
            Ok(Source::Node { code, bare, client }) => {
                asked.push((load, timing, code, bare, client))
            }
            Err(failure) => each(load, Read::Failed(failure), timing),
        }
    }
    let Some(client) = asked.first().map(|asked| asked.4.clone()) else {
        return;
    };
    let seats: Arc<[_]> = (asked.iter())
        .map(|(load, _, code, ..)| (*code, load.seat.clone(), load.generation))
        .collect();
    let arriving = move |code: abi::BlobId, now: Arrived| {
        for (_, seat, generation) in seats.iter().filter(|seat| seat.0 == code) {
            lock(seat).show(*generation, now.into());
        }
    };
    if let Some(components) = asked
        .first()
        .and_then(|entry| entry.0.asked_of.components.clone())
    {
        let faces = asked
            .extract_if(.., |entry| {
                listed_by_its_face(&entry.0, &components, &entry.2)
            })
            .collect::<Vec<_>>();
        for (kind, mut asked) in [(Component::Face, faces), (Component::View, asked)] {
            let codes = asked
                .iter()
                .map(|entry| (entry.2, entry.3))
                .collect::<Vec<_>>();
            components
                .read(&codes, kind, arriving.clone(), |(code, bare), read| {
                    let theirs = asked
                        .extract_if(.., |entry| entry.2 == code && entry.3 == bare)
                        .collect::<Vec<_>>();
                    for (load, mut timing, ..) in theirs {
                        let read = read.clone();
                        let done = caught(&load, &mut timing, |load, timing| match kind {
                            Component::Face => read_face(load, timing, read),
                            _ => read_listing(load, timing, read),
                        });
                        each(load, done.unwrap_or_else(Read::Failed), timing);
                    }
                })
                .await;
        }
        return;
    }
    let mut codes = Vec::new();
    for asked in &asked {
        if !codes.contains(&asked.2) {
            codes.push(asked.2);
        }
    }
    let mut again = Vec::new();
    kept_bytes_each(&client, &codes, arriving.clone(), |code, bytes| {
        let mut bytes = Some(bytes);
        let theirs: Vec<_> = asked.extract_if(.., |asked| asked.2 == code).collect();
        for (load, mut timing, _, bare, _) in theirs {
            let Some(bytes) = bytes.take() else {
                again.push((load, timing, code, bare));
                continue;
            };
            let view = bytes.map(|(blob, from)| view_in(blob, bare).map(|view| (view, from)));
            let done = caught(&load, &mut timing, |load, timing| {
                read_listing(load, timing, view)
            });
            each(load, done.unwrap_or_else(Read::Failed), timing);
        }
    })
    .await;
    for (load, mut timing, code, bare) in again {
        let view = view_of(&client, &code, bare, || arriving(code, Arrived::default())).await;
        let done = caught(&load, &mut timing, |load, timing| {
            read_listing(load, timing, view)
        });
        each(load, done.unwrap_or_else(Read::Failed), timing);
    }
    for (load, timing, ..) in asked {
        let failure = Failure::Refused(phrase!(nodes_answer_left_this_programs));
        each(load, Read::Failed(failure), timing);
    }
}

fn listed_by_its_face(
    load: &Load,
    components: &crate::backend::views::Components,
    code: &abi::BlobId,
) -> bool {
    let network = load.asked_of.on.get();
    let opened = network.is_none_or(|network| network.opened_here(load.program));
    let a_pane_holds_it = lock(&load.seat).instance != 0;
    let lifted = components.lifted(code).is_some();
    preload_compiles() && lifted && !opened && !a_pane_holds_it
}

fn caught<T>(
    load: &Load,
    timing: &mut LoadTiming,
    reading: impl FnOnce(&Load, &mut LoadTiming) -> T,
) -> Result<T, Failure> {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    catch_unwind(AssertUnwindSafe(|| reading(load, timing))).map_err(|panic| {
        let failure = loader_panic_with_stage("reading", &*panic);
        let reason = failure.to_string();
        log_source(load.program, None, "Failed", load.generation, &reason);
        timing.outcome = "Failed";
        failure
    })
}

#[cfg(test)]
const PANICS_READING: &str = "seat-tests-panics-reading";

fn read_source(load: &Load, timing: &mut LoadTiming) -> Source {
    #[cfg(test)]
    assert_ne!(load.program, PANICS_READING, "the read panicked");
    let (Some((blob, bare)), Some(client), None) = (
        load.code,
        load.asked_of.client.clone(),
        view_override(load.program),
    ) else {
        return Source::Read(Read::Loader);
    };
    timing.started = Some(Instant::now());
    timing.path = "read";
    Source::Node {
        code: blob,
        bare,
        client,
    }
}

fn read_listing(load: &Load, timing: &mut LoadTiming, bytes: ViewBytes) -> Read {
    let show = |stage: Slot| lock(&load.seat).show(load.generation, stage);
    timing.fetch = timing
        .started
        .map_or_else(Duration::default, |started| started.elapsed());
    match bytes {
        Ok(Some((view, from))) => {
            timing.blob = from;
            let manifest = manifest_text(&view).unwrap_or_default().to_owned();
            let size = view.len() as u64;
            drop(view);
            let asked_of_the_node = matches!(lock(&load.seat).slot, Slot::Fetching { .. });
            show(match asked_of_the_node {
                true => Slot::Fetching {
                    received: size,
                    total: Some(size),
                },
                false => Slot::Read,
            });
            Read::View(manifest)
        }
        Ok(None) => {
            let hash = load.code.map(|(code, _)| code_digest(&code));
            log_source(load.program, hash.as_ref(), "Missing", load.generation, "");
            (timing.hash, timing.outcome) = (hash, "Missing");
            show(Slot::Read);
            Read::None
        }
        Err(error) => {
            let reason = error.to_string();
            log_source(load.program, None, "Failed", load.generation, &reason);
            timing.outcome = "Failed";
            Read::Failed(Failure::of(error))
        }
    }
}

fn read_face(load: &Load, timing: &mut LoadTiming, bytes: ViewBytes) -> Read {
    match bytes {
        Ok(Some((text, from))) => {
            let hash = load.code.map(|(code, _)| code_digest(&code));
            log_source(load.program, hash.as_ref(), "Faced", load.generation, "");
            timing.fetch = timing
                .started
                .map_or_else(Duration::default, |started| started.elapsed());
            (timing.blob, timing.hash, timing.outcome) = (from, hash, "Faced");
            let manifest = std::str::from_utf8(&text).unwrap_or_default();
            Read::Face(manifest.to_owned())
        }
        other => read_listing(load, timing, other),
    }
}

impl Load {
    fn says(&self, manifest: Option<&str>) -> bool {
        let (generation, program, code) = (self.generation, self.program, self.code);
        lock(&self.seat).says(generation, program, &self.asked_of, code, manifest)
    }

    async fn until_it_waits_for_code(self) -> Option<rt::Fut<'static, ()>> {
        let waits = Arc::new(AtomicBool::new(false));
        let mut load: Option<rt::Fut<'static, ()>> = Some(Box::pin(self.run(waits.clone())));
        std::future::poll_fn(move |cx| {
            let ended = load
                .as_mut()
                .is_none_or(|load| load.as_mut().poll(cx).is_ready());
            match ended {
                true => Poll::Ready(None),
                false if waits.load(Ordering::Relaxed) => Poll::Ready(load.take()),
                false => Poll::Pending,
            }
        })
        .await
    }

    async fn run(self, waits_for_code: Arc<AtomicBool>) {
        let (loaded, timing) = self.loaded(&waits_for_code).await;
        let _settled = rt::task::blocking(move || self.settle(loaded, timing)).await;
    }

    async fn loaded(
        &self,
        waits_for_code: &AtomicBool,
    ) -> (std::thread::Result<Result<Loaded, Unloaded>>, LoadTiming) {
        use futures::FutureExt as _;
        use std::panic::AssertUnwindSafe;
        let mut timing = LoadTiming::default();
        let loading = View::load(
            self.program,
            self.code,
            &self.asked_of,
            self.generation,
            &self.seat,
            &mut timing,
            waits_for_code,
        );
        let loaded = AssertUnwindSafe(loading).catch_unwind().await;
        (loaded, timing)
    }

    pub(super) fn land(
        self,
        loading: impl FnOnce(&Load, &mut LoadTiming) -> Result<Loaded, Unloaded>,
    ) {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        let mut timing = LoadTiming::default();
        let loaded = catch_unwind(AssertUnwindSafe(|| loading(&self, &mut timing)));
        self.settle(loaded, timing);
    }

    fn settle(self, loaded: std::thread::Result<Result<Loaded, Unloaded>>, mut timing: LoadTiming) {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        let Load {
            program,
            generation,
            ..
        } = self;
        let asked_for = self.code.map(|(code, _)| code_digest(&code));
        let loaded = loaded.unwrap_or_else(|panic| {
            Err(Unloaded {
                hash: asked_for,
                failure: loader_panic_with_stage("loading", &*panic),
            })
        });
        let asks_again =
            (loaded.as_ref()).is_err_and(|unloaded| unloaded.failure.asks_again_by_itself());
        let waited = Instant::now();
        let mut locked = lock(&self.seat);
        timing.lock_wait = waited.elapsed();
        let key = crate::perf::Key::View {
            program,
            instance: locked.instance,
        };
        let installed = Instant::now();
        let landed = catch_unwind(AssertUnwindSafe(|| {
            install(
                program,
                &mut locked,
                generation,
                &self.asked_of,
                asked_for,
                loaded,
                &mut timing,
            )
        }));
        if let Err(panic) = &landed
            && locked.generation == generation
        {
            let failure = loader_panic_with_stage("installing", &**panic);
            locked.load_failed(
                program,
                asked_for,
                Unloaded {
                    hash: asked_for,
                    failure,
                },
            );
        }
        let claimed = matches!(landed, Ok(true)) && locked.instance != 0;
        let start = claimed.then(|| locked.start());
        let parked =
            (locked.to_start.as_ref()).is_some_and(|parked| parked.generation == generation);
        rail_moved();
        locked.wake.send_replace(());
        timing.install = installed.elapsed();
        if timing.started.is_some() {
            crate::perf::record(
                key,
                "install.lock_wait",
                timing.lock_wait.as_micros() as u64,
            );
            crate::perf::record(key, "install", timing.install.as_micros() as u64);
            timing.log(program);
        }
        drop(locked);
        if asks_again {
            self.asked_of.on.roster().asks_at_the_next_block();
        }
        #[cfg(feature = "ui")]
        if parked {
            entity::begin_start(self.seat.clone(), program);
        }
        #[cfg(not(feature = "ui"))]
        let _ = (parked, &self.seat);
        if let Some(generation) = start {
            queue(Load { generation, ..self });
        }
    }
}

fn loader_panic_with_stage(doing: &str, panic: &(dyn std::any::Any + Send)) -> Failure {
    let said = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message");
    Failure::Refused(phrase!(loader_stopped_doing_it, doing, why = said))
}

fn install(
    program: &'static str,
    locked: &mut Mounted,
    generation: u64,
    asked_of: &Connection,
    asked_for: Option<[u8; 32]>,
    loaded: Result<Loaded, Unloaded>,
    timing: &mut LoadTiming,
) -> bool {
    if locked.generation != generation {
        return false;
    }
    let from_the_node = view_override(program).is_none();
    let node_since_left = asked_of.stale();
    if from_the_node && node_since_left {
        return false;
    }
    locked.retry = None;
    locked.replacing = None;
    let loaded = match loaded {
        Ok(loaded) => loaded,
        Err(unloaded) => {
            let is_not_held = matches!(unloaded.failure, Failure::NotHeld);
            let is_of_a_kept_list = asked_of.on.roster().is_coming();
            let draws_a_view = matches!(locked.slot, Slot::Ready(_));
            match is_not_held && is_of_a_kept_list && !draws_a_view {
                true => locked.wait_for_the_list(),
                false => locked.load_failed(program, asked_for, unloaded),
            }
            return false;
        }
    };
    let Mounted {
        slot,
        instance,
        swap,
        to_start,
        outdated,
        retry,
        ..
    } = &mut *locked;
    match loaded {
        Loaded::Fresh(mut view) => {
            view.placed_in(*instance);
            view.goes_over();
            view.installed_generation = Some(generation);
            view.report_display_truncation();
            *slot = Slot::Ready(view);
            *outdated = None;
        }
        Loaded::Unchanged => *outdated = None,
        Loaded::Empty => {
            *slot = Slot::Empty;
            *outdated = None;
        }
        Loaded::Compiled(view) => {
            let listed = if *instance == 0 { view.unheld() } else { view };
            *slot = Slot::Compiled(listed);
            return true;
        }
        Loaded::Faced => {
            *slot = Slot::Faced;
            *outdated = None;
            return true;
        }
        Loaded::Seat { code, shown } => {
            if !matches!(slot, Slot::Ready(_)) {
                *slot = Slot::Compiled(code.clone());
            }
            *to_start = Some(Box::new(Parked {
                code,
                shown,
                generation,
                asked_of: asked_of.clone(),
                timing: std::mem::take(timing),
            }));
        }
        Loaded::Swap { code, shown } => {
            if let Slot::Ready(view) = slot
                && !view.runs(&code.hash)
            {
                view.stop();
            }
            *swap = Some(Box::new(Parked {
                code,
                shown,
                generation,
                asked_of: asked_of.clone(),
                timing: std::mem::take(timing),
            }));
            *retry = Some(Retry { code: None });
        }
    }
    false
}

/// `step`, or `None` once `gone` is true of the seat: the step is dropped where it waits, and the instance it was making ends with it.
pub(super) async fn unless<T>(
    mounted: &Mutex<Mounted>,
    gone: impl Fn(&Mounted) -> bool,
    step: impl Future<Output = T>,
) -> Option<T> {
    use futures::future::{Either, select};
    let went = until(mounted, gone);
    match select(std::pin::pin!(step), std::pin::pin!(went)).await {
        Either::Left((done, _)) => Some(done),
        Either::Right(_) => None,
    }
}

async fn until(mounted: &Mutex<Mounted>, is_so: impl Fn(&Mounted) -> bool) {
    let mut woken = lock(mounted).wake.subscribe();
    while !is_so(&lock(mounted)) {
        if woken.changed().await.is_err() {
            return;
        }
    }
}

pub(super) async fn every_pane_has_its_code(on: &super::roster::On) {
    while let Some(seat) = a_pane_waiting_for_its_code(on) {
        until(&seat, |seat| !seat.waits_for_its_code()).await;
    }
}

fn a_pane_waiting_for_its_code(on: &super::roster::On) -> Option<Arc<Mutex<Mounted>>> {
    let network = on.get()?;
    let seats = lock(&network.seats);
    let waiting = seats.values().find(|seat| lock(seat).waits_for_its_code());
    waiting.cloned()
}

pub(super) async fn swap_in(mounted: Arc<Mutex<Mounted>>, program: &'static str) {
    let started = {
        let mut locked = lock(&mounted);
        let Some(pending) = locked.swap.take() else {
            return;
        };
        if pending.generation != locked.generation {
            return;
        }
        let another_step_runs = locked.step.is_some();
        let Slot::Ready(old) = &mut locked.slot else {
            return;
        };
        let finishes_first = old.goes_on_as(&pending.code.hash) && old.holds_a_persons_work();
        let not_now =
            old.ticking() || another_step_runs || finishes_first || old.has_input_to_answer();
        if not_now {
            locked.swap = Some(pending);
            return;
        }
        let alive = old.alive.clone();
        locked.step = Some(Step::Swapping { rekeyed_at: None });
        (pending, alive)
    };
    let (pending, alive) = started;
    let Parked {
        code,
        shown,
        generation,
        asked_of,
        mut timing,
    } = *pending;
    let prepared = View::replacement(
        program,
        &code,
        &alive,
        &mounted,
        generation,
        &shown,
        &mut timing,
    )
    .await;
    {
        let waited = Instant::now();
        let mut locked = lock(&mounted);
        timing.lock_wait = waited.elapsed();
        let installed = Instant::now();
        let left = view_override(program).is_none() && asked_of.stale();
        let stale = locked.generation != generation || left;
        let current = Some(locked.generation);
        let rekeyed = locked.step
            == Some(Step::Swapping {
                rekeyed_at: current,
            });
        if rekeyed && !left {
            let current = locked.generation;
            let mounted: &mut Mounted = &mut locked;
            match mounted.to_start.as_mut() {
                Some(start) => {
                    start.code = code.clone();
                    start.shown = shown.clone();
                    mounted.slot = Slot::Compiled(code.clone());
                }
                None => {
                    mounted.swap = Some(Box::new(Parked {
                        code: code.clone(),
                        shown: shown.clone(),
                        generation: current,
                        asked_of: asked_of.clone(),
                        timing: LoadTiming::default(),
                    }));
                }
            }
        }
        let is_acted_in = locked.is_acted_in(&alive);
        let prepared = prepared.filter(|prepared| prepared.is_err() || !is_acted_in);
        if stale {
            drop(prepared);
        } else if let Some(prepared) = prepared {
            let Mounted {
                slot,
                instance,
                retry,
                outdated,
                ..
            } = &mut *locked;
            let swapped_in = prepared.and_then(|(fresh, reopen)| {
                swapped(slot, Box::new(fresh), &alive).map(|fresh| (fresh, reopen))
            });
            match swapped_in {
                Ok((mut fresh, reopen)) => {
                    if reopen && let Some(network) = asked_of.on.get() {
                        reopen_place(&network, program, *instance, Restart::Fresh);
                    }
                    fresh.placed_in(*instance);
                    fresh.installed_generation = Some(generation);
                    fresh.report_display_truncation();
                    log_source(program, fresh.hash.as_ref(), "Swapped", generation, "");
                    *slot = Slot::Ready(fresh);
                    *retry = None;
                    *outdated = None;
                }
                Err(failure) => {
                    let reason = failure.to_string();
                    log_source(program, Some(&code.hash), "Failed", generation, &reason);
                    *retry = Some(Retry { code: None });
                    *outdated = Some(failure);
                }
            }
        } else {
            locked.swap = Some(Box::new(Parked {
                code,
                shown,
                generation,
                asked_of,
                timing: LoadTiming::default(),
            }));
        }
        rail_moved();
        locked.wake.send_replace(());
        timing.install = installed.elapsed();
        if timing.started.is_some() {
            let key = crate::perf::Key::View {
                program,
                instance: locked.instance,
            };
            crate::perf::record(
                key,
                "install.lock_wait",
                timing.lock_wait.as_micros() as u64,
            );
            crate::perf::record(key, "install", timing.install.as_micros() as u64);
            timing.log(program);
        }
    }
    step_ended(mounted).await;
}

pub(super) async fn start_in(mounted: Arc<Mutex<Mounted>>, program: &'static str) {
    let (pending, instance, card) = {
        let mut locked = lock(&mounted);
        let Some(pending) = locked.to_start.take() else {
            return;
        };
        if pending.generation != locked.generation {
            return;
        }
        (pending, locked.instance, locked.card)
    };
    let Parked {
        code,
        shown,
        generation,
        asked_of,
        mut timing,
        ..
    } = *pending;
    let mut left = None;
    let start = async {
        let on = asked_of.current();
        let fresh = View::seated_from(program, instance, &code, &shown, &on, &mut timing).await?;
        let session = on.on.session_of_its_reader().await;
        if !card {
            left = super::left::found(&on, program, instance, &session).await;
        }
        let state = left.as_ref().map(|left| left.state.clone());
        fresh
            .started_from(state, &shown, &mut timing)
            .await
            .map(|(fresh, _)| fresh)
    };
    let moved_on = |seat: &Mounted| seat.generation != generation;
    let Some(started) = unless(&mounted, moved_on, start).await else {
        return;
    };
    let (state, reason) = match &started {
        Ok(_) => ("Ready", String::new()),
        Err(failure) => ("Failed", failure.to_string()),
    };
    log_source(program, Some(&code.hash), state, generation, &reason);
    timing.outcome = state;
    let loaded = started
        .map(|fresh| Loaded::Fresh(Box::new(fresh)))
        .map_err(|failure| Unloaded {
            hash: Some(code.hash),
            failure,
        });
    let asked_for = code.blob.map(|blob| code_digest(&blob));
    let waited = Instant::now();
    let mut locked = lock(&mounted);
    timing.lock_wait = waited.elapsed();
    let installed = Instant::now();
    install(
        program,
        &mut locked,
        generation,
        &asked_of,
        asked_for,
        loaded,
        &mut timing,
    );
    let took_its_state_up =
        locked.generation == generation && locked.drawn_and_unfaulted().is_some();
    if let Some(left) = left.filter(|_| took_its_state_up)
        && let Slot::Ready(view) = &mut locked.slot
    {
        left.taken_up();
        view.from = Some(left);
    }
    rail_moved();
    locked.wake.send_replace(());
    timing.install = installed.elapsed();
    if timing.started.is_some() {
        let key = crate::perf::Key::View {
            program,
            instance: locked.instance,
        };
        crate::perf::record(
            key,
            "install.lock_wait",
            timing.lock_wait.as_micros() as u64,
        );
        crate::perf::record(key, "install", timing.install.as_micros() as u64);
        timing.log(program);
    }
}

pub(super) async fn keep_in(mounted: Arc<Mutex<Mounted>>) {
    let (landing, alive) = {
        let mut locked = lock(&mounted);
        if locked.step.is_some() {
            return;
        }
        let Mounted {
            slot,
            put_by,
            leaves_meanwhile,
            ..
        } = &mut *locked;
        let Slot::Ready(view) = slot else {
            return;
        };
        let put_by = (put_by.as_mut()).filter(|put_by| !put_by.asked);
        let is_wanted = put_by.is_some() || leaves_meanwhile.is_some();
        let due = view.keep_due() || (is_wanted && view.may_be_asked());
        if !due {
            return;
        }
        if let Some(put_by) = put_by {
            put_by.asked = true;
        }
        let asked = (view.begin_keep(), view.alive.clone());
        locked.step = Some(Step::Keeping);
        asked
    };
    let landed = super::view::next(&landing).await;
    {
        let mut locked = lock(&mounted);
        let Mounted {
            slot,
            put_by,
            leaves_meanwhile,
            ..
        } = &mut *locked;
        if let Slot::Ready(view) = slot
            && Arc::ptr_eq(&view.alive, &alive)
        {
            match landed {
                Landed::Fault(death @ Fault::Runner(_)) if view.ran_on => {
                    view.end(death.to_string())
                }
                death @ Landed::Fault(Fault::Runner(_)) => view.parked = Some(death),
                landed => {
                    let state = view.kept_landed(landed);
                    if let (Some(to), Some(state)) = (leaves_meanwhile.take(), &state) {
                        to.keep(state.clone());
                    }
                    if let (Some(put_by), Some(state)) = (put_by, state) {
                        put_by.asked = true;
                        LeftFor::NextStart(put_by.path.clone()).keep(state);
                    }
                }
            }
        }
    }
    step_ended(mounted).await;
}

async fn left_at(mounted: &Arc<Mutex<Mounted>>, Leaving { alive, to }: Leaving) {
    let alive = &alive;
    let in_flight = left_view(&mut lock(mounted), alive)
        .filter(|view| view.ticking())
        .map(|view| view.landing());
    if let Some(landing) = in_flight {
        if let Some(view) = left_view(&mut lock(mounted), alive) {
            view.stop();
        }
        let landed = super::view::next(&landing).await;
        if let Some(view) = left_view(&mut lock(mounted), alive) {
            view.left_its_tick(landed);
        }
    }
    let asked = left_view(&mut lock(mounted), alive)
        .filter(|view| view.fault.is_none())
        .map(|view| {
            let landing = view.begin_state();
            view.stop();
            landing
        });
    if let Some(landing) = asked {
        let landed = super::view::next(&landing).await;
        let state = left_view(&mut lock(mounted), alive).and_then(|view| view.left_landed(landed));
        if let Some(state) = state {
            to.keep(state);
        }
    }
}

/// Carries out the `Step::Leaving` that `Mounted::leave_state` began.
pub(super) async fn leave_in(mounted: Arc<Mutex<Mounted>>, leaving: Leaving) {
    left_at(&mounted, leaving).await;
    step_ended(mounted).await;
}

fn left_view<'a>(locked: &'a mut Mounted, alive: &Arc<()>) -> Option<&'a mut View> {
    match &mut locked.slot {
        Slot::Ready(view) => Arc::ptr_eq(&view.alive, alive).then_some(view.as_mut()),
        _ => None,
    }
}

pub(super) async fn take_up(mounted: Arc<Mutex<Mounted>>) {
    let (alive, death, generation, pane) = {
        let mut locked = lock(&mounted);
        if locked.step.is_some() || locked.swap.is_some() {
            return;
        }
        let pane = locked.instance;
        let Slot::Ready(view) = &mut locked.slot else {
            return;
        };
        if view.ticking() {
            return;
        }
        let Some(Landed::Fault(Fault::Runner(death))) = &view.parked else {
            return;
        };
        let death = death.clone();
        let alive = view.alive.clone();
        let generation = view.installed_generation;
        view.ran_on = false;
        locked.step = Some(Step::TakingUp);
        (alive, death, generation, pane)
    };
    let overtaken = |seat: &Mounted| {
        let same_view = matches!(&seat.slot, Slot::Ready(view) if Arc::ptr_eq(&view.alive, &alive));
        !same_view || seat.swap.is_some() || seat.instance != pane
    };
    let runs_on = |seat: &Mounted| matches!(&seat.slot, Slot::Ready(dead) if dead.ran_on);
    let gone = |seat: &Mounted| overtaken(seat) || runs_on(seat);
    let revived = unless(&mounted, gone, View::revived(&mounted, &alive)).await;
    if revived.is_none()
        && let Some(dead) = left_view(&mut lock(&mounted), &alive).filter(|dead| dead.ran_on)
    {
        dead.parked = None;
        dead.end(death.clone());
    }
    if let Some(revived) = revived {
        let mut locked = lock(&mounted);
        let Mounted { slot, instance, .. } = &mut *locked;
        match revived.and_then(|fresh| swapped(slot, Box::new(fresh), &alive)) {
            Ok(mut fresh) => {
                fresh.placed_in(*instance);
                fresh.installed_generation = generation;
                *slot = Slot::Ready(fresh);
            }
            Err(failure) => match slot {
                Slot::Ready(dead) if Arc::ptr_eq(&dead.alive, &alive) => {
                    dead.parked = None;
                    dead.end(format!("{death} (not taken up again: {failure})"));
                }
                _ => {}
            },
        }
    }
    step_ended(mounted).await;
}

pub(super) fn swapped(
    slot: &mut Slot,
    mut fresh: Box<View>,
    alive: &Arc<()>,
) -> Result<Box<View>, Failure> {
    let Slot::Ready(old) = slot else {
        return Err(Failure::left());
    };
    if !Arc::ptr_eq(&old.alive, alive) {
        return Err(Failure::changed());
    }
    fresh.frame_rev = old.frame_rev + 1;
    fresh.carried = crate::runtime::kernel::carried(old);
    fresh.from = old.from.take();
    let left = old.farewell.take();
    fresh.farewell = fresh.farewell.take().or(left);
    let mut pictures = std::mem::take(&mut old.pictures);
    let own = std::mem::take(&mut fresh.pictures);
    pictures.carry(own);
    if pictures.hold(fresh.tree.now(), old.program) {
        fresh.pending.push(wire::Event::Resync);
    }
    fresh.pictures = pictures;
    fresh.goes_over();
    Ok(fresh)
}

pub(super) enum Loaded {
    Fresh(Box<View>),
    Unchanged,
    Swap { code: Box<ViewCode>, shown: String },
    Empty,
    Faced,
    Compiled(Box<ViewCode>),
    Seat { code: Box<ViewCode>, shown: String },
}

pub(super) struct Unloaded {
    pub(super) hash: Option<[u8; 32]>,
    pub(super) failure: Failure,
}

pub(super) fn log_source(
    program: &str,
    hash: Option<&[u8; 32]>,
    state: &str,
    generation: u64,
    reason: &str,
) {
    tracing::info!(
        target: "ducktape::app",
        program,
        hash = %hash.map_or_else(|| "-".to_owned(), |hash| noded_client::hex::hex_encode(hash)),
        state,
        gen = generation,
        reason = %if reason.is_empty() { "-" } else { reason },
        "view_source"
    );
}

#[derive(Default)]
pub(super) struct LoadTiming {
    pub(super) path: &'static str,
    pub(super) started: Option<Instant>,
    pub(super) hash: Option<[u8; 32]>,
    pub(super) outcome: &'static str,
    pub(super) blob: &'static str,
    pub(super) code: &'static str,
    pub(super) fetch: Duration,
    pub(super) compile: Duration,
    pub(super) instantiate: Duration,
    pub(super) snapshot: Duration,
    pub(super) snapshot_bytes: usize,
    pub(super) restore: Duration,
    pub(super) init: Duration,
    pub(super) first_frame: Option<Duration>,
    pub(super) lock_wait: Duration,
    pub(super) install: Duration,
}

impl LoadTiming {
    pub(super) fn log(&self, program: &str) {
        let ms = |duration: Duration| duration.as_millis();
        let word = |word: &'static str| if word.is_empty() { "-" } else { word };
        let hash = self.hash.map_or_else(
            || "-".to_owned(),
            |hash| noded_client::hex::hex_encode(&hash),
        );
        let first_frame = self
            .first_frame
            .map_or_else(|| "-".to_owned(), |frame| ms(frame).to_string());
        let total = self.started.map_or(0, |started| ms(started.elapsed()));
        tracing::info!(
            target: "ducktape::perf",
            program,
            hash = %hash,
            path = self.path,
            outcome = self.outcome,
            blob = word(self.blob),
            code = word(self.code),
            fetch_ms = ms(self.fetch),
            compile_ms = ms(self.compile),
            instantiate_ms = ms(self.instantiate),
            snapshot_ms = ms(self.snapshot),
            snapshot_bytes = self.snapshot_bytes,
            restore_ms = ms(self.restore),
            init_ms = ms(self.init),
            first_frame_ms = %first_frame,
            lock_wait_ms = ms(self.lock_wait),
            install_ms = ms(self.install),
            total_ms = total,
            "view_load"
        );
    }
}

pub(super) fn view_override(program: &str) -> Option<PathBuf> {
    let dir = crate::backend::dirs().views_override.as_ref()?;
    let path = dir.join(format!("{}_view.wasm", super::slug(program)));
    path.is_file().then_some(path)
}

#[cfg(feature = "ui")]
mod animation_frame;
#[cfg(feature = "ui")]
mod awaited;
#[cfg(feature = "ui")]
mod entity;
#[cfg(feature = "ui")]
mod frames;
#[cfg(feature = "ui")]
mod keys_wait;
#[cfg(feature = "ui")]
mod notice;
#[cfg(feature = "ui")]
pub(super) mod past_a_slice;
#[cfg(feature = "ui")]
mod standin;
#[cfg(feature = "ui")]
mod visits;
#[cfg(feature = "ui")]
mod way;

#[cfg(feature = "ui")]
pub use entity::{Backgrounded, MayEnd, Placed, Seat, Settled, Shown, serve_starts};
#[cfg(feature = "ui")]
pub use frames::{Framed, MOST_NESTED, Opener};
#[cfg(feature = "ui")]
pub use standin::Standin;
#[cfg(feature = "ui")]
pub(crate) use standin::Stop;
#[cfg(feature = "ui")]
pub use way::Until;

/// What a Back the shell took came to at the seat in front
/// ([`Seat::back`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    /// The view heard it: it goes back inside itself.
    Heard,
    /// The view has nowhere to go back to: the shell leaves the program.
    Leave,
}

#[cfg(test)]
mod entity_tests;
#[cfg(test)]
mod first_frame_tests;
#[cfg(test)]
pub(super) mod tests;
