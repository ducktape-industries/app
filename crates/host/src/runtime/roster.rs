//! The networks the app holds, each a [`Network`] bound to one chain: its node [`Connection`],
//! roster, seats and notifiers; the rail rows drawn from a roster, the loads a connect or a new
//! block starts, and the reading of a `duck://` link against a roster.
use super::faces::{Face, Faces};
use super::names::Names;
use super::*;
use crate::shortcuts::Hears;
use abi::carrier::crosspond::{self, LinkId};
use ducktape_locale::{Phrase, Tongue, Words};

/// What every view is handed: its session, whether a node has said which account its key holds, which
/// programs the network runs under another id, which each view is told as its own program sees it, and
/// where the network's halo that runs on this computer answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Props {
    session: wire::methods::Session,
    account_learned: bool,
    names: Arc<Names>,
    halo: Option<wire::methods::HaloDoor>,
}

/// What the app says in a language of a network that is away: a title and a note.
pub type SaysAway = Arc<dyn Fn(Tongue) -> (Words, Words) + Send + Sync>;

/// Whose a view's things on this device are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reader<'a> {
    /// The device's: no key is seated.
    Device,
    /// Not known yet: no node has said which account the seated key holds.
    Unlearned,
    /// The seated key's: a node said it holds no account.
    Key(&'a str),
    /// The account's, and the key seated for it.
    Account(u64, &'a str),
}

impl Props {
    pub fn with_names(self, names: Arc<Names>) -> Self {
        Self { names, ..self }
    }

    pub fn with_halo(self, halo: Option<wire::methods::HaloDoor>) -> Self {
        Self { halo, ..self }
    }

    /// Tells the views what leads any device to their network, as the app shows it.
    pub fn with_lead(mut self, lead: Option<wire::methods::Lead>) -> Self {
        self.session.lead = lead;
        self
    }

    pub(super) fn halo(&self) -> Option<wire::methods::HaloDoor> {
        self.halo.clone()
    }

    pub(super) fn session(&self) -> &wire::methods::Session {
        &self.session
    }

    /// The session as the view of `program` is told it.
    pub(super) fn session_of(&self, program: &str) -> wire::methods::Session {
        wire::methods::Session {
            runs_as: self.names.told_to(program),
            ..self.session.clone()
        }
    }

    fn reader(&self) -> Reader<'_> {
        let key = self.session.signer.as_str();
        match (key.is_empty(), self.session.account) {
            (true, _) => Reader::Device,
            (false, Some(number)) => Reader::Account(number, key),
            (false, None) if self.account_learned => Reader::Key(key),
            (false, None) => Reader::Unlearned,
        }
    }
}

pub(super) fn reader(props: &Option<Props>) -> Reader<'_> {
    props.as_ref().map_or(Reader::Device, Props::reader)
}

pub fn props(
    connected: bool,
    network: &str,
    key: &str,
    account: Option<Option<u64>>,
    endpoint: &str,
) -> Props {
    Props {
        session: wire::methods::Session {
            connected,
            chain_id: network.into(),
            signer: key.into(),
            account: account.flatten(),
            endpoint: endpoint.into(),
            runs_as: Vec::new(),
            lead: None,
        },
        account_learned: account.is_some(),
        names: Arc::default(),
        halo: None,
    }
}

pub fn key_props(key: Option<&crate::backend::KeySeat>, t: ducktape_locale::Tongue) -> Vec<u8> {
    use crate::backend::KeySeat;
    use wire::methods::KeyState;
    let Some(key) = key else {
        return wire::encode(&KeyState::Absent);
    };
    wire::encode(&match key {
        KeySeat::Closed => KeyState::Closed,
        KeySeat::Opening => KeyState::Opening,
        KeySeat::Open(public) => KeyState::Open(public.clone()),
        KeySeat::Password => KeyState::Password,
        KeySeat::Locked => KeyState::Locked,
        KeySeat::Failed(why) => KeyState::Failed(why.said().said(t).to_string()),
    })
}

#[derive(Clone)]
pub(super) struct Connection {
    pub(super) client: Option<crate::backend::RpcClient>,
    pub(super) network: String,
    pub(super) chain: String,
    pub(super) seat: Option<crate::backend::NetworkSeat>,
    pub(super) rev: u64,
    pub(super) live: Option<Arc<dyn crate::backend::live::Session>>,
    pub(super) components: Option<Arc<crate::backend::views::Components>>,
    pub(super) on: On,
}

/// A linked network's user, acting here through its home network, the one held under `home_seat`'s chain.
#[derive(Clone)]
pub struct Guest {
    pub home_seat: crate::backend::NetworkSeat,
    pub to: abi::NetworkId,
    pub link: LinkId,
    pub peer: LinkId,
    pub account: u64,
}

impl Guest {
    pub(super) fn home(&self) -> Option<Arc<Network>> {
        of_chain(self.home_seat.chain())
    }

    fn home_client(&self) -> Option<crate::backend::RpcClient> {
        let (client, _) = self.home()?.reached_client()?;
        Some(client)
    }
}

#[derive(Clone)]
pub(super) struct On(std::sync::Weak<Network>);

impl On {
    pub(super) fn of(network: &Arc<Network>) -> Self {
        Self(Arc::downgrade(network))
    }

    /// Asked of a node for no network: no roster, no seats.
    pub(super) fn none() -> Self {
        Self(std::sync::Weak::new())
    }

    pub(super) fn get(&self) -> Option<Arc<Network>> {
        self.0.upgrade()
    }

    pub(super) fn is(&self, network: &Arc<Network>) -> bool {
        std::ptr::eq(self.0.as_ptr(), Arc::as_ptr(network))
    }

    pub(super) async fn session_of_its_reader(&self) -> Option<Props> {
        let mut to_come = self.get()?.reader_to_come.subscribe();
        let _ = to_come.wait_for(|to_come| !to_come).await;
        self.get()?.props.borrow().clone()
    }

    /// `ask` of its node (`None` while it is connected to none), asked again each time the network is reached after a
    /// node could not be asked: it answers what a node said, or that its network went.
    pub(super) async fn asked<T, F>(
        &self,
        mut ask: impl FnMut(Option<crate::backend::RpcClient>) -> F,
    ) -> Result<T, crate::backend::blobs::Fetch>
    where
        F: Future<Output = Result<T, crate::backend::blobs::Fetch>>,
    {
        use crate::backend::blobs::Fetch;
        loop {
            let Some(network) = self.get() else {
                return Err(Fetch::Unreachable(noded_client::words::no_node()));
            };
            let mut reached = network.reached.subscribe();
            let client = network.reached_client().map(|(client, _)| client);
            drop(network);
            let unreached = match ask(client).await {
                Err(Fetch::Unreachable(reason)) => reason,
                answered => return answered,
            };
            if reached.changed().await.is_err() {
                return Err(Fetch::Unreachable(unreached));
            }
        }
    }

    pub(super) fn roster(&self) -> Roster {
        self.get()
            .map(|network| network.roster.clone())
            .unwrap_or_default()
    }
}

/// A connected chain refused: the network is bound to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherChain {
    pub bound: String,
    pub reached: String,
}

/// What a network last reached: its connection, by number, and the newest block that one told. A
/// refusal the chain or a dead path gave can read otherwise only once one of the two moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Reached {
    pub(super) rev: u64,
    pub(super) head: u64,
}

/// Resolves once the network is on another connection than `at`'s; `false` once it is gone.
pub(super) async fn reconnected(
    reached: &mut tokio::sync::watch::Receiver<Reached>,
    at: Reached,
) -> bool {
    reached.wait_for(|now| now.rev != at.rev).await.is_ok()
}

/// One network the app holds: bound to its chain at its first connect and
/// to no other after, with its node connection, roster, seats, the session
/// its views get, the notifiers and the answering parts running on it, and the writes it holds until
/// a block carries them.
pub struct Network {
    pub(super) id: u64,
    pub(super) connection: Mutex<Connection>,
    pub(super) roster: Roster,
    pub(super) faces: Faces,
    pub(super) seats: Registry,
    pub(super) places: super::SeatPlaces,
    chain: OnceLock<String>,
    guest: Mutex<Option<Guest>>,
    reads: RosterReads,
    checked: std::sync::atomic::AtomicU64,
    opened: Mutex<std::collections::BTreeSet<String>>,
    pub(super) props: tokio::sync::watch::Sender<Option<Props>>,
    pub(super) key: tokio::sync::watch::Sender<Option<Vec<u8>>>,
    pub(super) reader_to_come: tokio::sync::watch::Sender<bool>,
    pub(super) reached: tokio::sync::watch::Sender<Reached>,
    pub(crate) away: tokio::sync::watch::Sender<Option<SaysAway>>,
    pub(super) said: Mutex<Option<super::notifier::Said>>,
    pub(super) notifiers: super::notifier::Notifiers,
    pub(super) answerers: super::answers::Answerers,
    pub(super) outbox: super::kernel::WriteQueue,
    given: Mutex<std::collections::HashMap<&'static str, crate::backend::blobs::Blob>>,
    pub(super) unsealing: super::unseal::ByProgram,
}

impl Drop for Network {
    fn drop(&mut self) {
        let worked_on: Vec<_> = std::mem::take(&mut *lock(&self.seats))
            .into_values()
            .filter(|seat| Arc::strong_count(seat) > 1)
            .collect();
        if worked_on.is_empty() {
            return;
        }
        // elsewhere: what drops the network last may hold one of its seats
        drop(rt::task::spawn(async move {
            for seat in worked_on {
                lock(&seat).leave();
            }
        }));
    }
}

impl Connection {
    fn none(rev: u64, on: On) -> Self {
        Self {
            client: None,
            network: String::new(),
            chain: String::new(),
            seat: None,
            rev,
            live: None,
            components: None,
            on,
        }
    }
}

impl Network {
    pub fn new() -> Arc<Self> {
        Self::over(Roster::default())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(roster: Roster) -> Arc<Self> {
        Self::over(roster)
    }

    fn over(roster: Roster) -> Arc<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let network = Arc::new(Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            connection: Mutex::new(Connection::none(0, On::none())),
            roster,
            faces: Default::default(),
            seats: Registry::default(),
            places: Default::default(),
            chain: OnceLock::new(),
            guest: Mutex::new(None),
            reads: RosterReads::default(),
            checked: Default::default(),
            opened: Mutex::default(),
            props: tokio::sync::watch::channel(None).0,
            key: tokio::sync::watch::channel(None).0,
            reader_to_come: Default::default(),
            reached: Default::default(),
            away: Default::default(),
            said: Mutex::new(None),
            notifiers: Default::default(),
            answerers: Default::default(),
            outbox: Default::default(),
            given: Default::default(),
            unsealing: Default::default(),
        });
        lock(&network.connection).on = On::of(&network);
        let mut every = lock(every());
        every.retain(|held| held.strong_count() > 0);
        every.push(Arc::downgrade(&network));
        drop(every);
        network
    }

    /// How its views hear that it is away; none while its node answers.
    pub fn says_it_is_away(&self, says: Option<SaysAway>) {
        self.away.send_replace(says);
    }

    /// The code this device hands over itself for `program`, whatever the roster lists.
    pub(super) fn given(&self, program: &str) -> Option<crate::backend::blobs::Blob> {
        lock(&self.given).get(program).cloned()
    }

    fn given_hashes(&self) -> Vec<[u8; 32]> {
        lock(&self.given)
            .values()
            .map(|code| code.sha256())
            .collect()
    }

    pub(super) fn give(&self, program: &'static str, code: crate::backend::blobs::Blob) {
        lock(&self.given).insert(program, code);
    }

    pub(super) fn take(
        &self,
        client: &crate::backend::RpcClient,
        seat: &crate::backend::NetworkSeat,
        verified: bool,
    ) -> Connection {
        let chain = seat.chain();
        let mut connection = lock(&self.connection);
        connection.rev += 1;
        connection.client = Some(client.clone());
        connection.network = seat.network().to_owned();
        connection.chain = chain.to_owned();
        connection.seat = Some(seat.clone());
        let guest = lock(&self.guest).clone();
        connection.live = Some(match &guest {
            Some(guest) => {
                let through = guest.clone();
                let home = Box::new(move || through.home_client());
                crate::backend::live::carried(home, &guest.home_seat, guest.to)
            }
            None => crate::backend::live::session(client, seat),
        });
        connection.components = Some(Arc::new(crate::backend::views::Components::new(
            client.clone(),
            chain,
            verified,
        )));
        if guest.is_none() {
            self.outbox.reach(client, seat);
        }
        self.reached
            .send_modify(|reached| reached.rev = connection.rev);
        connection.clone()
    }

    pub fn host_as_guest(&self, guest: Guest) {
        *lock(&self.guest) = Some(guest);
    }

    pub(super) fn components(&self) -> Option<Arc<crate::backend::views::Components>> {
        lock(&self.connection).components.clone()
    }

    pub(crate) fn still_connected(&self, rev: u64) -> bool {
        let connection = lock(&self.connection);
        connection.rev == rev && connection.client.is_some()
    }

    pub fn reached_client(
        &self,
    ) -> Option<(crate::backend::RpcClient, crate::backend::NetworkSeat)> {
        let connection = lock(&self.connection);
        Some((connection.client.clone()?, connection.seat.clone()?))
    }

    /// The node it is on, if on one, handed to `act` while no other can take its place.
    pub(super) fn with_client<T>(
        &self,
        act: impl FnOnce(Option<&crate::backend::RpcClient>) -> T,
    ) -> T {
        act(lock(&self.connection).client.as_ref())
    }

    /// The seat of the network it is on now: its key, under its chain.
    pub fn seat(&self) -> Option<crate::backend::NetworkSeat> {
        lock(&self.connection).seat.clone()
    }

    pub fn guest(&self) -> Option<Guest> {
        lock(&self.guest).clone()
    }

    /// The chain it is bound to: none before its first connect.
    pub fn chain(&self) -> Option<&str> {
        self.chain.get().map(String::as_str)
    }

    /// Bound to `chain` where it is bound to none yet. A node of another chain than it is bound to is refused.
    pub fn bind(&self, chain: &str) -> Result<(), OtherChain> {
        let bound = self.chain.get_or_init(|| chain.to_owned());
        match bound == chain {
            true => Ok(()),
            false => Err(OtherChain {
                bound: bound.clone(),
                reached: chain.to_owned(),
            }),
        }
    }

    /// A node of `chain` was connected: bound to `chain` at the first, its
    /// log held in the centre for whoever its session names, its notifiers
    /// stopped, its drawn views on it from here on, and the roster read so
    /// every seat's code is asked again of it and its notifiers start on it.
    /// `verified`: everything it answers is verified.
    /// A node of another chain than it is bound to is refused, and nothing
    /// moves.
    pub fn connected(
        self: &Arc<Self>,
        client: &crate::backend::RpcClient,
        seat: &crate::backend::NetworkSeat,
        verified: bool,
    ) -> Result<(), OtherChain> {
        let chain = seat.chain();
        self.bind(chain)?;
        self.recall_opened(chain);
        super::notify::center().lock().hold(chain);
        let session = self.props.borrow().clone();
        if let Some(session) = session {
            super::notify::session_moved(chain, &session);
        }
        self.notifiers.stop_all();
        self.answerers.stop_all();
        let snapshot = self.take(client, seat, verified);
        for seat in lock(&self.seats).values() {
            lock(seat).goes_over();
        }
        self.notifiers.reached();
        super::kernel::say_kept(self, &snapshot);
        self.read_roster(snapshot);
        Ok(())
    }

    /// Its node let go (it left the network): a read, a load or a request
    /// still out to it is refused from now on (`rev` moves), so none lands
    /// its answers after it, every notifier on it stops, and its views are
    /// asked of no node until the next connect. Nothing to let go when no
    /// node was connected.
    pub fn disconnected(&self) {
        let mut connection = lock(&self.connection);
        if connection.client.is_some() {
            *connection = Connection::none(connection.rev + 1, connection.on.clone());
            self.reached
                .send_modify(|reached| reached.rev = connection.rev);
            drop(connection);
            self.notifiers.stop_all();
            self.answerers.leave();
        }
    }

    pub fn live_way_lost(&self) {
        let live = lock(&self.connection).live.clone();
        if let Some(live) = live {
            live.way_lost();
        }
    }

    pub fn deployments_checked(self: &Arc<Self>) {
        use std::sync::atomic::Ordering;
        self.checked.fetch_add(1, Ordering::SeqCst);
        let asked_of = lock(&self.connection).clone();
        self.read_roster(asked_of);
    }

    /// Everything is asked again, so why a view or the list was not read is over until that read ends.
    pub fn views_start_over(&self) {
        self.roster.starts_over();
        for seat in lock(&self.seats).values() {
            lock(seat).start_over();
        }
        self.notifiers.start_over();
        rail_moved();
    }

    /// Somebody else than before reads this network, whom its node may answer where it refused the one before: the views
    /// start over, and what is followed from the connect that comes with this on joins no follow asked before.
    pub fn another_reads(&self) {
        if let Some((client, _)) = self.reached_client() {
            super::kernel::joins_no_follow_from_before(client.endpoint());
        }
        self.views_start_over();
    }

    /// The person asked for the programs again: why they were not read is over until this read ends.
    pub fn ask_again(self: &Arc<Self>) {
        self.roster.asked_again();
        rail_moved();
        self.deployments_checked();
    }

    /// No computer of the network can be asked for its programs, for `why`: what waits for them says so until they start
    /// over or the person asks again.
    pub fn out_of_reach(&self, why: Phrase) {
        let unreached = Failure::Unreachable(why);
        self.roster.read_failed(&self.seats, unreached);
    }

    fn recall_opened(&self, chain: &str) {
        let kept = crate::backend::load_opened(chain);
        let mut opened = lock(&self.opened);
        let unkept: Vec<String> = opened.difference(&kept).cloned().collect();
        opened.extend(kept);
        drop(opened);
        if !unkept.is_empty() {
            crate::backend::save_opened(chain, unkept);
        }
    }

    pub(super) fn opens(&self, program: &str) {
        let first = lock(&self.opened).insert(program.to_owned());
        let chain = self.chain().filter(|_| first);
        if let Some(chain) = chain {
            crate::backend::save_opened(chain, [program.to_owned()]);
        }
    }

    pub(super) fn opened_here(&self, program: &str) -> bool {
        (lock(&self.opened).iter()).any(|opened| self.roster.current(opened) == program)
    }

    fn read_roster(self: &Arc<Self>, asked_of: Connection) {
        let rev = asked_of.rev;
        if asked_of.client.is_none() || !self.reads.asked(rev) {
            return;
        }
        let network = self.clone();
        let ended = move || {
            if network.reads.ended(rev) {
                let now = lock(&network.connection).clone();
                network.read_roster(now);
            }
        };
        if !spawn_roster_read(self.clone(), asked_of, ended) {
            self.reads.ended(rev);
        }
    }

    pub fn roster(&self) -> &Roster {
        &self.roster
    }

    pub fn head_reached(self: &Arc<Self>, height: u64) {
        self.reached.send_modify(|reached| reached.head = height);
        // a read under way says itself when the next one is due
        if self.roster.due(height) && !self.reads.under_way() {
            self.deployments_checked();
        }
    }

    /// Resolves once what no node answered may be asked again: at a connect or its next block;
    /// `false` once the network is gone.
    pub(crate) fn when_reached(&self) -> impl Future<Output = bool> + use<> {
        let mut reached = self.reached.subscribe();
        async move { reached.changed().await.is_ok() }
    }

    pub fn rail(&self, roster: &Roster) -> Vec<RailRow> {
        roster.rail_among(&self.seats, &self.faces)
    }

    /// What the view in `roster`'s `sidebar` role says a new window opens first.
    pub fn start(&self, roster: &Roster) -> SidebarSays {
        self.sidebar_names(roster, |listing| listing.starts.clone())
    }

    /// The program whose view lists the person's notices here: the one the view in `roster`'s
    /// `sidebar` role names, where the network lists it, else the one the app carries. None until
    /// that view was read.
    pub fn notices(&self, roster: &Roster) -> Option<&'static str> {
        match self.sidebar_seats(roster, |listing| listing.notices.clone()) {
            SidebarSeats::Unread => None,
            SidebarSeats::Nobody => Some(self.carried_notices()),
            SidebarSeats::View(program) => Some(program),
        }
    }

    pub(crate) fn view_name(&self, program: &str) -> Option<Phrase> {
        match self.faces.of(program)? {
            Face::View { listing, .. } => Some(label_of(program, Some(&listing))),
            Face::NoView => None,
        }
    }

    /// The program whose view stays over every screen here: the one the view in `roster`'s
    /// `sidebar` role names, where the network lists it and its code knows the place. One built
    /// before there was such a place would draw its whole page over the window, and the person could
    /// reach nothing beneath.
    pub fn over_all(&self, roster: &Roster) -> SidebarSeats {
        let named = self.sidebar_seats(roster, |listing| listing.over_all.clone());
        let SidebarSeats::View(program) = named else {
            return named;
        };
        match self.faces.of(program) {
            None => SidebarSeats::Unread,
            Some(Face::View { listing, .. }) if knows_the_place(&listing) => named,
            Some(Face::View { .. } | Face::NoView) => SidebarSeats::Nobody,
        }
    }

    /// What stands in an empty tab here: the page the view in `roster`'s `sidebar` role names for one
    /// among its own, else the app's list of the programs.
    pub fn empty_tab(&self, roster: &Roster) -> EmptyTab {
        let says = self.sidebar_names(roster, |listing| listing.new_tab.clone());
        match (says, roster.slotted()) {
            (SidebarSays::Unread, _) => EmptyTab::Coming,
            (SidebarSays::At(route), Some(program)) => EmptyTab::Page { program, route },
            (SidebarSays::At(_) | SidebarSays::Nothing, _) => EmptyTab::Programs,
        }
    }

    fn sidebar_seats(
        &self,
        roster: &Roster,
        line: impl Fn(&Listing) -> Option<String>,
    ) -> SidebarSeats {
        let path = match self.sidebar_names(roster, line) {
            SidebarSays::Unread => return SidebarSeats::Unread,
            SidebarSays::Nothing => return SidebarSeats::Nobody,
            SidebarSays::At(path) => path,
        };
        let program = roster.named(path.strip_prefix('@').unwrap_or(&path));
        match roster.lists(&program) {
            true => SidebarSeats::View(intern(&program)),
            false => SidebarSeats::Nobody,
        }
    }

    /// A test hands the carried view over itself (`carry_notices_for_test`): code handed over there
    /// is compiled in place, which every window opened in one would wait for.
    fn carried_notices(&self) -> &'static str {
        use crate::backend::notices_view;
        let hands_it_over = !cfg!(any(test, feature = "test-support"));
        if hands_it_over && self.given(notices_view::NAME).is_none() {
            self.give(notices_view::NAME, notices_view::carried());
        }
        notices_view::NAME
    }

    fn sidebar_names(
        &self,
        roster: &Roster,
        line: impl Fn(&Listing) -> Option<String>,
    ) -> SidebarSays {
        let Some(sidebar) = roster.slotted() else {
            return SidebarSays::Nothing;
        };
        match self.view_says(sidebar, line) {
            Some(Some(path)) => SidebarSays::At(path),
            Some(None) => SidebarSays::Nothing,
            None if self.faces.of(sidebar).is_some() || self.failed(sidebar) => {
                SidebarSays::Nothing
            }
            None => SidebarSays::Unread,
        }
    }

    pub(super) fn failed(&self, program: &str) -> bool {
        let seats = lock(&self.seats);
        let mut theirs = (seats.iter())
            .filter(|((name, _), _)| *name == program)
            .map(|(_, seat)| matches!(lock(seat).slot, Slot::Failed(_)))
            .peekable();
        theirs.peek().is_some() && theirs.all(|failed| failed)
    }

    /// The views `roster` lists that lay Spotlight out, as their code last said on this device.
    pub fn spotlights(&self, roster: &Roster) -> Vec<SpotlightOffer> {
        let listed = roster.listed_codes().into_iter();
        listed
            .filter_map(|(program, code)| {
                let lays_out = |listing: &Listing| {
                    let asks_more = super::view::spotlight::asks_beside(listing)?;
                    Some(SpotlightOffer {
                        program,
                        name: listing.name.clone(),
                        says_of_itself: listing.description.clone(),
                        code,
                        asks_more,
                    })
                };
                self.view_says(program, lays_out)?
            })
            .collect()
    }

    pub fn shortcuts(&self, roster: &Roster) -> Vec<Hears> {
        let listed = roster.listed_codes().into_iter();
        let hears = listed.filter_map(|(program, _)| {
            let hears = |listing: &Listing| Hears {
                program,
                name: listing.name.clone(),
                shortcuts: listing.shortcuts.clone(),
            };
            self.view_says(program, hears)
        });
        hears.filter(|view| !view.shortcuts.is_empty()).collect()
    }

    /// The code of a view this network lists, read from its node, or off this device where it was
    /// read before; none where the code ships no view.
    pub async fn view_code(
        &self,
        (code, bare): (abi::BlobId, bool),
    ) -> crate::backend::views::Read {
        let (components, client) = {
            let connection = lock(&self.connection);
            (connection.components.clone(), connection.client.clone())
        };
        let view = crate::backend::views::Component::View;
        match (components, client) {
            (Some(components), _) => components.one(code, bare, view, |_, _| {}).await,
            (None, Some(client)) => {
                crate::backend::views::view_of(&client, &code, bare, || {}).await
            }
            (None, None) => Err(crate::backend::blobs::Fetch::Unreachable(phrase!(
                not_connected_to_node_yet
            ))),
        }
    }

    pub fn parse_link(&self, roster: &Roster, link: &str) -> Link {
        match parse_link_among(link, &self.rail(roster)) {
            Link::Chain(mut parsed) if self.chain() == Some(parsed.chain.to_string().as_str()) => {
                parsed.program = roster.named(&parsed.program);
                Link::Chain(parsed)
            }
            other => other,
        }
    }

    pub(super) fn view_says<T>(&self, program: &str, read: impl Fn(&Listing) -> T) -> Option<T> {
        let seats = lock(&self.seats);
        let mut theirs = (seats.iter())
            .filter(|((name, _), _)| *name == program)
            .map(|(_, seat)| lock(seat))
            .peekable();
        let mut failed = theirs.peek().is_some();
        for seat in theirs {
            if let Some(listing) = seat.slot.listing() {
                return Some(read(listing));
            }
            failed &= matches!(seat.slot, Slot::Failed(_));
        }
        match self.faces.of(program) {
            Some(Face::View { listing, .. }) if !failed => Some(read(&listing)),
            _ => None,
        }
    }

    /// What a card calls each of `programs` ([`super::consent::called`]).
    pub(crate) fn called<'a>(
        &self,
        programs: impl IntoIterator<Item = &'a str>,
    ) -> std::collections::BTreeMap<String, ducktape_locale::InEach<Words>> {
        let listed: Vec<String> = (self.roster.lock().iter())
            .map(|program| program.name.clone())
            .collect();
        let itself = |program: &str| match self.faces.of(program) {
            Some(Face::View { listing, .. }) => consent::Itself::Named(listing.name.clone()),
            Some(Face::NoView) => consent::Itself::Nothing,
            None => consent::Itself::Unread,
        };
        let called = |program: &'a str| {
            let called = consent::called(program, &listed, itself);
            (program.to_owned(), called)
        };
        programs.into_iter().map(called).collect()
    }

    pub fn min_width(&self, program: &str) -> Option<f32> {
        self.view_says(program, |listing| listing.min_width as f32)
    }

    pub fn width(&self, program: &str) -> Option<f32> {
        self.window_size(program).0
    }

    pub fn height(&self, program: &str) -> Option<f32> {
        self.window_size(program).1
    }

    fn window_size(&self, program: &str) -> (Option<f32>, Option<f32>) {
        let said = self.view_says(program, |listing| (listing.width, listing.height));
        let (width, height) = said.unwrap_or_default();
        (
            width.map(|width| width as f32),
            height.map(|height| height as f32),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn compiled_for_test(&self, program: &'static str, min_width: u32) {
        let mut seats = lock(&self.seats);
        if !seats.keys().any(|(name, _)| *name == program) {
            seats.insert((program, 0), Mounted::seat());
        }
        for ((name, _), seat) in seats.iter() {
            if *name == program {
                let code = ViewCode::listed_for_test(program, "", min_width);
                self.faces
                    .wear_for_test(program, Some(code.listing.clone()));
                lock(seat).slot = Slot::Compiled(code);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn sized_for_test(&self, program: &'static str, width: Option<u32>, height: Option<u32>) {
        let listing = Listing {
            name: Phrase::as_is(program),
            width,
            height,
            ..Default::default()
        };
        self.faces.wear_for_test(program, Some(listing));
        let seat = Mounted::seat();
        lock(&seat).slot = Slot::Listed;
        lock(&self.seats).insert((program, 0), seat);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reader_is_to_come(&self) -> bool {
        *self.reader_to_come.borrow()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn checked(&self) -> u64 {
        self.checked.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reached(&self) -> Option<(String, String)> {
        let connection = lock(&self.connection);
        let named = (connection.network.clone(), connection.chain.clone());
        connection.client.as_ref().map(|_| named)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bind_for_test(&self, chain: &str) {
        let _ = self.chain.set(chain.to_owned());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seated(&self, program: &str, instance: u64) -> bool {
        lock(&self.seats)
            .keys()
            .any(|(name, at)| *name == program && *at == instance)
    }
}

pub async fn visit(
    home: (crate::backend::RpcClient, crate::backend::NetworkSeat),
    to: [u8; 32],
    account: u64,
) -> Result<Guest, Phrase> {
    let (home, home_seat) = home;
    let Some((link, peer)) = open_link(&home, &home_seat, to).await? else {
        let home_network = home_seat.network();
        return Err(phrase!(home_network_has_no_open_link, home_network));
    };
    Ok(Guest {
        home_seat,
        to,
        link,
        peer,
        account,
    })
}

async fn open_link(
    home: &crate::backend::RpcClient,
    seat: &crate::backend::NetworkSeat,
    to: abi::NetworkId,
) -> Result<Option<(LinkId, LinkId)>, Phrase> {
    use crosspond_role::{Query, Reply};
    let (network, layer) = (seat.network(), noded_client::wire::Layer::Preconfirmed);
    let mut after = None;
    loop {
        let asked = Query::To {
            network: to,
            after,
            limit: None,
        };
        let Reply::Linked { links, next } = crosspond(home, seat, layer, &asked).await? else {
            return Err(noded_client::words::misanswered("crosspond", network));
        };
        for link in links {
            let row = crosspond(home, seat, layer, &Query::Link { link }).await?;
            let Reply::Link(Some(row)) = row else {
                continue;
            };
            if let Some(peer) = confirmed_peer(&row) {
                return Ok(Some((link, peer)));
            }
        }
        let Some(next) = next else {
            return Ok(None);
        };
        after = Some(next);
    }
}

fn confirmed_peer(link: &crosspond::Link) -> Option<LinkId> {
    link.peer.filter(|_| !link.closed)
}

pub(super) async fn crosspond(
    home: &crate::backend::RpcClient,
    seat: &crate::backend::NetworkSeat,
    layer: noded_client::wire::Layer,
    query: &crosspond_role::Query,
) -> Result<crosspond_role::Reply, Phrase> {
    let (network, signer) = (seat.network(), seat.query_signer());
    let answer = home
        .role_query(
            layer,
            &*signer,
            network.as_bytes(),
            abi::role::CROSSPOND,
            abi::encode(query),
        )
        .await
        .map_err(noded_client::Asked::said)?;
    abi::decode(&answer).map_err(|refusal| noded_client::words::unread(&refusal.sentence))
}

impl Connection {
    /// What signs its queries: its network's seated key, else the device's reader.
    pub(super) fn signer(&self) -> Arc<dyn noded_client::Signer> {
        match &self.seat {
            Some(seat) => seat.query_signer(),
            None => crate::contract::os().reader(),
        }
    }

    pub(super) fn stale(&self) -> bool {
        let current = |network: Arc<Network>| lock(&network.connection).rev == self.rev;
        !self.on.get().is_some_and(current)
    }

    pub(super) fn current(&self) -> Connection {
        self.on
            .get()
            .map_or_else(|| self.clone(), |network| lock(&network.connection).clone())
    }
}

fn every() -> &'static Mutex<Vec<std::sync::Weak<Network>>> {
    static EVERY: OnceLock<Mutex<Vec<std::sync::Weak<Network>>>> = OnceLock::new();
    EVERY.get_or_init(Mutex::default)
}

/// Every network the app holds now, each held by its owner (the shell's
/// network entities, a host's own): what a device-wide act walks. It reads
/// their seats under `Network::seats`' lock and keeps none, since a view ends
/// as its pane closes only while nothing else holds its seat; a test hands the
/// act its own networks (`quitting_among`), never this process's.
pub(super) fn networks() -> Vec<Arc<Network>> {
    let mut every = lock(every());
    every.retain(|held| held.strong_count() > 0);
    every.iter().filter_map(std::sync::Weak::upgrade).collect()
}

/// This device has left `chain`: what was still to go out there never does, also once it joins again. An open network
/// that has the turn to keep its writes takes them away itself; where none has it, they are cleared here.
pub fn forget_writes(chain: &str) -> rt::task::Task {
    let open = networks().into_iter();
    for network in open.filter(|network| network.chain() == Some(chain)) {
        network.outbox.forget();
    }
    rt::task::spawn(super::kernel::clear_kept(chain))
}

/// A network the app has open and reaches: its node, its name, and its linked-network user.
pub struct OpenNetwork {
    pub client: crate::backend::RpcClient,
    pub seat: crate::backend::NetworkSeat,
    pub guest: Option<Guest>,
}

pub fn open_network(network: &str) -> Option<OpenNetwork> {
    networks().into_iter().find_map(|held| {
        let (client, seat) = held.reached_client()?;
        (seat.network() == network).then(|| OpenNetwork {
            client,
            seat,
            guest: held.guest(),
        })
    })
}

/// The network bound to `chain`, if the app holds one: for what reaches
/// the app naming a chain alone (the push server's notices, its reads).
pub(super) fn of_chain(chain: &str) -> Option<Arc<Network>> {
    networks()
        .into_iter()
        .find(|network| network.chain() == Some(chain))
}

/// The chain the node answering `status` serves, as this device tells it apart.
pub fn chain_of(status: &crate::backend::NodeStatus) -> String {
    chain_named(&status.network, &status.genesis)
}

/// The chain id `duck://` links name a network by, its name and genesis salt; spelled the same for
/// a name no link can carry, which tells it apart here and links nowhere.
pub fn chain_named(network: &str, genesis: &[u8; 32]) -> String {
    let salt = noded_client::hex::hex_encode(&genesis[..4]);
    format!("{network}#{salt}")
}

/// A roster as a node last listed it, every program and its code, and
/// which of them fill the network's roles; shared by whoever holds
/// a clone: a network's, which its node's reads fill, its views load from
/// and its windows draw, or a test's own. A change tells
/// the rail ([`changes_channel`]), never a window.
#[derive(Clone, Default)]
pub struct Roster {
    programs: Arc<Mutex<Vec<crate::backend::views::Program>>>,
    bound: Arc<Mutex<Bound>>,
}

#[derive(Default)]
struct Bound {
    asked_of: Option<u64>,
    roles: Option<crate::backend::views::Roles>,
    renames: Vec<(String, String)>,
    gives_contents: std::collections::HashMap<abi::BlobId, bool>,
    /// The id each code says it was written as, `None` for one that says none.
    written_as: std::collections::HashMap<abi::BlobId, Option<String>>,
    due: Due,
    listed: Listed,
    /// What this device kept of the list was read, whether it held one.
    recalled: bool,
}

/// Whether a node listed the network's programs since it was connected.
#[derive(Clone, Default)]
enum Listed {
    /// The first read is asked for or on its way.
    #[default]
    Asked,
    /// It failed: the next block's read, a connect, the views starting over or a Try again asks again.
    Failed(Failure),
    /// It failed, and the person asked again: this read's end says how it went.
    AskedAgain,
    Read,
}

/// Where a network's list of programs stands, as the desktop's bar and the phone's Home say it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgramList {
    #[default]
    Coming,
    /// No node could be asked for it.
    Unreached,
    /// What came does not hash to what the network names.
    Mismatched,
    /// It could not be read: the log has why.
    Unread,
    /// It was not read, and the person asked for it again.
    AskedAgain,
    Read,
}

#[derive(Clone, Copy, Default)]
enum Due {
    #[default]
    Unknown,
    Never,
    At(u64),
}

/// A network's roster reads: for each connect one in flight at most, its first included, and one asked for during it
/// follows it. A new connect waits for no read of the node before.
#[derive(Default)]
struct RosterReads(Mutex<(u64, RosterRead)>);

/// Where the roster reads of the newest connect stand.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RosterRead {
    /// No read is in flight.
    #[default]
    Idle,
    /// A read is in flight, and none was asked for since it began.
    Reading,
    /// A read is in flight, and another was asked for since it began.
    AskedAgain,
}

impl RosterReads {
    /// Whether the read asked for at connect `rev` starts now.
    fn asked(&self, rev: u64) -> bool {
        let mut reads = lock(&self.0);
        let (newest, read) = *reads;
        if rev < newest {
            return false;
        }
        let starts = rev > newest || read == RosterRead::Idle;
        *reads = match starts {
            true => (rev, RosterRead::Reading),
            false => (rev, RosterRead::AskedAgain),
        };
        starts
    }

    /// The read in flight at connect `rev` ended; whether another was asked for meanwhile.
    fn ended(&self, rev: u64) -> bool {
        let mut reads = lock(&self.0);
        reads.0 == rev && std::mem::take(&mut reads.1) == RosterRead::AskedAgain
    }

    fn under_way(&self) -> bool {
        lock(&self.0).1 != RosterRead::Idle
    }
}

/// What a network's roster says of one program.
#[derive(Clone)]
pub(super) enum ProgramListing {
    /// No read of the node has listed the network's programs yet.
    NotRead,
    /// The read that was to list them failed.
    Unread(Failure),
    /// A read listed the network's programs, and this one is not among them.
    Absent,
    /// The code the read roster names for it, and whether it is a view-only entry.
    Code(abi::BlobId, bool),
}

impl ProgramListing {
    pub(super) fn read(&self) -> bool {
        !matches!(self, ProgramListing::NotRead | ProgramListing::Unread(_))
    }

    pub(super) fn code(&self) -> Option<(abi::BlobId, bool)> {
        match self {
            ProgramListing::Code(code, bare) => Some((*code, *bare)),
            ProgramListing::NotRead | ProgramListing::Unread(_) | ProgramListing::Absent => None,
        }
    }
}

impl Roster {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, Vec<crate::backend::views::Program>> {
        self.programs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn listed_codes(&self) -> Vec<(&'static str, (abi::BlobId, bool))> {
        let listed = self.lock();
        let codes = listed.iter();
        codes
            .map(|program| (intern(&program.name), (program.code, program.bare)))
            .collect()
    }

    pub(super) fn codes(&self) -> Vec<abi::BlobId> {
        self.lock().iter().map(|program| program.code).collect()
    }

    fn bound(&self) -> std::sync::MutexGuard<'_, Bound> {
        self.bound
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every role of the network with the program that fills it, for whoever looks a program up by its
    /// role: `None` until the node's programs role answered.
    pub fn roles(&self) -> Option<abi::Roles> {
        let bound = self.bound();
        bound.roles.as_ref().map(|roles| roles.every.clone())
    }

    /// The offices among them: what is asked before an op goes there, and whose own view is trusted.
    pub fn offices(&self) -> Option<abi::Roles> {
        let bound = self.bound();
        bound.roles.as_ref().map(|roles| roles.offices.clone())
    }

    pub(crate) fn mark_provider(&self) -> Option<&'static str> {
        let bound = self.bound();
        let program = bound.roles.as_ref()?.every.bound("profile").ok()?;
        Some(intern(program))
    }

    pub(crate) fn slotted(&self) -> Option<&'static str> {
        let bound = self.bound();
        let roles = &bound.roles.as_ref()?.every;
        let program = intern(roles.bound(crate::runtime::slot::ROLE).ok()?);
        drop(bound);
        Some(program).filter(|program| self.lists(program))
    }

    pub(super) fn renamed_from(&self, program: &str) -> Vec<String> {
        self.bound()
            .renames
            .iter()
            .rev()
            .filter(|(_, to)| to == program)
            .map(|(from, _)| from.clone())
            .collect()
    }

    /// Which program each id names here.
    pub fn names(&self) -> Names {
        let programs = self.lock();
        let bound = self.bound();
        let listed = (programs.iter())
            .map(|program| {
                let written_as = bound.written_as.get(&program.code).cloned().flatten();
                (program.name.clone(), written_as)
            })
            .collect();
        Names::new(bound.renames.clone(), listed)
    }

    /// The program an id in a link or an address names here ([`Names::named`]).
    pub fn named(&self, id: &str) -> String {
        self.names().named(id).to_owned()
    }

    /// The program `id` names for the view of `own` ([`Names::asked_by`]).
    pub(super) fn asked_by(&self, own: &str, id: &str) -> String {
        self.names().asked_by(own, id).to_owned()
    }

    /// The id `program` goes by now, after a rename: what a person has of it follows it there.
    pub fn current(&self, program: &str) -> String {
        self.with_current(program, str::to_owned)
    }

    /// Use the name while the roster still binds it: for places that move with an alias.
    pub(super) fn with_current<T>(&self, program: &str, read: impl FnOnce(&str) -> T) -> T {
        let bound = self.bound();
        let current = bound.renames.iter().find(|(from, _)| from == program);
        read(current.map_or(program, |(_, to)| to.as_str()))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn renamed(&self, renames: Vec<(String, String)>) {
        self.bound().renames = renames;
    }

    /// The role bindings as if the programs role had answered `roles`, each an office.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bind(&self, roles: Option<abi::Roles>) {
        self.bound().roles = roles.map(crate::backend::views::Roles::all_offices);
    }

    /// One role more, which is no office.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seat(&self, role: &str, program: &str) {
        let mut bound = self.bound();
        let roles = bound.roles.get_or_insert_default();
        let every = roles.every.iter();
        roles.every = (every.map(|(role, program)| (role.to_owned(), program.clone())))
            .chain([(role.to_owned(), program.to_owned())])
            .collect();
    }

    /// A roster of its own that lists `programs`, for a test to draw or
    /// open.
    #[cfg(any(test, feature = "test-support"))]
    pub fn listing(programs: &[&str]) -> Self {
        let roster = Self::default();
        roster.lock().extend(
            programs
                .iter()
                .map(|program| crate::backend::views::Program {
                    name: (*program).into(),
                    code: LISTED_FOR_TEST,
                    bare: false,
                }),
        );
        roster.bound().listed = Listed::Read;
        roster
    }

    /// A roster no read has listed, the last one failed `because`, for a test to draw.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unlisted(because: &str) -> Self {
        let roster = Self::default();
        roster.bound().listed =
            Listed::Failed(Failure::Unreachable(noded_client::words::own(because)));
        roster
    }

    /// A roster this device kept nothing for, its node still asked: a test's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn awaited() -> Self {
        let roster = Self::default();
        roster.bound().recalled = true;
        roster
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn kept_listing(programs: &[&str]) -> Self {
        let roster = Self::listing(programs);
        let mut bound = roster.bound();
        (bound.listed, bound.recalled) = (Listed::Asked, true);
        drop(bound);
        roster
    }

    /// Lists what `listed` lists, as a node's read would: a test's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn relist_from(&self, listed: &Roster) {
        let programs = listed.lock().clone();
        relist(self, programs);
        let (said, recalled) = {
            let bound = listed.bound();
            (bound.listed.clone(), bound.recalled)
        };
        let mut bound = self.bound();
        (bound.listed, bound.recalled) = (said, recalled);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn list_for_test(&self, program: crate::backend::views::Program) {
        self.lock().push(program);
        self.bound().listed = Listed::Read;
    }

    pub(crate) fn clear(&self) {
        let mut bound = self.bound();
        bound.due = Due::Unknown;
        bound.listed = Listed::Asked;
        bound.recalled = false;
        drop(bound);
        relist(self, Vec::new());
    }

    pub(super) fn code(&self, program: &str) -> Option<(abi::BlobId, bool)> {
        self.lock()
            .iter()
            .find(|entry| entry.name == program)
            .map(|entry| (entry.code, entry.bare))
    }

    pub(super) fn program_listing(&self, program: &str) -> ProgramListing {
        let listed = self.bound().listed.clone();
        match (listed, self.code(program)) {
            (_, Some((code, bare))) => ProgramListing::Code(code, bare),
            (Listed::Asked | Listed::AskedAgain, None) => ProgramListing::NotRead,
            (Listed::Failed(failure), None) => ProgramListing::Unread(failure),
            (Listed::Read, None) => ProgramListing::Absent,
        }
    }

    pub fn list(&self) -> ProgramList {
        match &self.bound().listed {
            Listed::Asked => ProgramList::Coming,
            Listed::AskedAgain => ProgramList::AskedAgain,
            Listed::Read => ProgramList::Read,
            Listed::Failed(Failure::Unreachable(_)) => ProgramList::Unreached,
            Listed::Failed(Failure::HashMismatch(_)) => ProgramList::Mismatched,
            Listed::Failed(_) => ProgramList::Unread,
        }
    }

    pub fn recalls(&self) -> bool {
        let awaits_it = {
            let bound = self.bound();
            !bound.recalled && matches!(bound.listed, Listed::Asked)
        };
        awaits_it && self.lock().is_empty()
    }

    /// The next block reads the list again, and so asks again for each view and notifier that did not come:
    /// a node could not be asked for one, or a person asks for one again.
    pub(super) fn asks_at_the_next_block(&self) {
        self.bound().due = Due::Unknown;
    }

    /// A read of the programs failed: every seat waiting for the list says why, unless an earlier read listed them.
    fn read_failed(&self, registry: &Registry, failure: Failure) {
        let registry = lock(registry);
        let mut bound = self.bound();
        bound.due = Due::Unknown;
        if matches!(bound.listed, Listed::Read) {
            return;
        }
        bound.listed = Listed::Failed(failure.clone());
        drop(bound);
        for ((program, _), seat) in registry.iter() {
            let is_listed = self.lists(program);
            let mut seat = lock(seat);
            let is_told = !is_listed || seat.is_waiting_for_the_list();
            if is_told {
                seat.list_unread(&failure);
            }
        }
        drop(registry);
        rail_moved();
    }

    fn starts_over(&self) {
        let mut bound = self.bound();
        if !matches!(bound.listed, Listed::Read) {
            bound.listed = Listed::Asked;
        }
    }

    pub(super) fn asked_again(&self) {
        let mut bound = self.bound();
        if matches!(bound.listed, Listed::Failed(_)) {
            bound.listed = Listed::AskedAgain;
        }
    }

    pub(super) fn is_coming(&self) -> bool {
        matches!(self.list(), ProgramList::Coming | ProgramList::AskedAgain)
    }

    pub(super) fn was_read(&self) -> bool {
        matches!(self.bound().listed, Listed::Read)
    }

    fn lists_nothing_yet(&self) -> bool {
        !self.was_read() && self.lock().is_empty()
    }

    fn kept(&self) -> crate::backend::views::Kept {
        let programs = self.lock().clone();
        let bound = self.bound();
        crate::backend::views::Kept {
            roles: bound.roles.clone(),
            renames: bound.renames.clone(),
            programs,
        }
    }

    /// What was read out of the code of each program listed, as this device keeps it.
    fn of_codes(&self) -> crate::backend::views::OfCodes {
        let programs = self.lock().clone();
        let bound = self.bound();
        let mut of_codes = crate::backend::views::OfCodes::default();
        for code in programs.into_iter().map(|program| program.code) {
            let written_as = bound.written_as.get(&code).cloned();
            (of_codes.written_as).extend(written_as.map(|written_as| (code, written_as)));
            let gives = bound.gives_contents.get(&code).copied();
            (of_codes.gives_contents).extend(gives.map(|gives| (code, gives)));
        }
        of_codes
    }

    /// Whether `program` gives what stands at its own links.
    pub fn gives_contents(&self, program: &str) -> bool {
        let Some((code, bare)) = self.code(program) else {
            return false;
        };
        !bare && self.bound().gives_contents.get(&code) == Some(&true)
    }

    /// The codes of `programs` that `is_known` holds nothing of yet, each once.
    fn unread(
        &self,
        programs: &[crate::backend::views::Program],
        is_known: impl Fn(&Bound, &abi::BlobId) -> bool,
    ) -> Vec<(abi::BlobId, bool)> {
        let bound = self.bound();
        let mut codes: Vec<(abi::BlobId, bool)> = Vec::new();
        for program in programs.iter().filter(|program| !program.bare) {
            let asked = codes.iter().any(|(code, _)| *code == program.code);
            if !is_known(&bound, &program.code) && !asked {
                codes.push((program.code, false));
            }
        }
        codes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn declares_for_test(&self, program: &str, section: &[u8]) {
        use sha2::Digest as _;
        let code = abi::BlobId::Sha256(sha2::Sha256::digest(section).into());
        self.list_for_test(crate::backend::views::Program {
            name: program.into(),
            code,
            bare: false,
        });
        let serves = crate::runtime::artifact::gives_contents(section);
        self.bound().gives_contents.insert(code, serves);
    }

    /// The code `program` is listed at says it was written as `id`: a test's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn written_for_test(&self, program: &str, id: &str) {
        let (code, _) = self.code(program).expect("a program listed for the test");
        self.bound().written_as.insert(code, Some(id.to_owned()));
    }

    /// Whether it lists `program`: a link to anything else names nothing.
    pub fn lists(&self, program: &str) -> bool {
        self.code(program).is_some()
    }

    pub(super) fn due(&self, height: u64) -> bool {
        match self.bound().due {
            Due::Unknown => true,
            Due::Never => false,
            Due::At(at) => height.saturating_add(1) >= at,
        }
    }
}

pub fn slug(program: &str) -> String {
    super::store::escaped(program)
}

pub fn named(program: &str) -> &str {
    program.rsplit_once('/').map_or(program, |(_, name)| name)
}

/// What a reader calls `program`: the name its view goes by, as `listing` has it.
fn label_of(program: &str, listing: Option<&Listing>) -> Phrase {
    let named = listing.map(|listing| listing.name.clone());
    named
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| Phrase::as_is(name_as_read(program)))
}

/// The name a program goes by wherever no view of its own names it.
pub fn name_as_read(program: &str) -> String {
    let spaced = named(program).replace('-', " ");
    let mut letters = spaced.chars();
    let first = letters.next().map(|first| first.to_uppercase());
    first.into_iter().flatten().chain(letters).collect()
}

type Changes = futures::channel::mpsc::UnboundedSender<()>;

fn changes() -> &'static Mutex<Option<Changes>> {
    static CHANGES: OnceLock<Mutex<Option<Changes>>> = OnceLock::new();
    CHANGES.get_or_init(Mutex::default)
}

/// The rail's wake: one message each time the roster or a seat moved in a
/// way [`Roster::rail`] reads, from whichever thread moved it. Installing
/// it replaces the one before; the app installs one; of the tests only
/// `a_seat_claimed_or_dropped_wakes_the_rail` does (the others' rails are
/// refreshed by hand, and no loader thread wakes their scheduler).
pub fn changes_channel() -> futures::channel::mpsc::UnboundedReceiver<()> {
    let (send, receive) = futures::channel::mpsc::unbounded();
    *changes().lock().expect("roster changes") = Some(send);
    receive
}

pub(super) fn relist(
    roster: &Roster,
    programs: Vec<crate::backend::views::Program>,
) -> Vec<crate::backend::views::Program> {
    let mut listed = roster.lock();
    let previous = std::mem::replace(&mut *listed, programs);
    let moved = previous != *listed;
    drop(listed);
    if moved {
        listing_moved();
    }
    previous
}

fn listing_moved() {
    rail_moved();
    super::kernel::describe::keep_listed();
    super::kernel::languages::keep_listed();
}

pub(super) fn rail_moved() {
    if let Some(send) = &*changes().lock().expect("roster changes") {
        let _ = send.unbounded_send(());
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) const LISTED_FOR_TEST: abi::BlobId = abi::BlobId::Sha256([0; 32]);

pub(super) fn code_digest(code: &abi::BlobId) -> [u8; 32] {
    let mut digest = [0; 32];
    let bytes = code.digest();
    digest[..bytes.len()].copy_from_slice(bytes);
    digest
}

/// Why a listed program's view is not drawn yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Note {
    Loading,
    Failed,
}

impl Note {
    pub fn said(self, t: ducktape_locale::Tongue) -> ducktape_locale::Words {
        match self {
            Note::Loading => say!(t, loading),
            Note::Failed => say!(t, failed),
        }
    }
}

/// The programs the rail lists, in the rail's order (the views no group
/// holds, by their manifest's `order` and then the roster's; then each
/// group by name, its members the same way), with the name each one's
/// view gives itself ([`name_as_read`] until the manifest is read) and
/// whether it has a view at all.
#[derive(Clone, Debug, PartialEq)]
pub struct RailRow {
    pub program: &'static str,
    pub label: Phrase,
    /// The icon its view's manifest declares (`icons/hammer.svg`); empty
    /// until the manifest is read, and for a view that declares none (on the
    /// session's rail, also for one the app does not bundle).
    pub icon: String,
    /// The tint its view's manifest declares: the colour of its tile on a
    /// phone's Home (the desktop rail draws none). `Tint::None` until the
    /// manifest is read, and for a view that declares none.
    pub tint: Tint,
    pub group: Option<Phrase>,
    /// The manifest's description (Home's tile and product page); empty
    /// until the manifest is read.
    pub description: Phrase,
    pub places: Vec<Place>,
    /// `Some` while the seat is on its way or failed; `None` once drawn.
    pub note: Option<Note>,
    pub ships: Ships,
    /// How far its code has come on this device (its readiest seat's):
    /// what a count of the programs being prepared reads.
    pub prep: Prep,
    pub door: Door,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Door {
    Rail,
    Settings,
    LinksOnly,
}

/// What `reader` calls the group these stand in.
pub fn group_said(members: &[&RailRow], reader: Tongue) -> Words {
    let group = members.iter().find_map(|row| row.group.as_ref());
    group.map(|group| group.said(reader)).unwrap_or_default()
}

/// A view a network lists that a person can pick to lay Spotlight out: which code it is now, and
/// what it asks for beside Spotlight, for which it is never run as one.
#[derive(Clone, Debug, PartialEq)]
pub struct SpotlightOffer {
    pub program: &'static str,
    pub name: Phrase,
    pub says_of_itself: Phrase,
    pub code: (abi::BlobId, bool),
    pub asks_more: Vec<Capability>,
}

const SETTINGS_GROUP: &str = "Settings";

impl RailRow {
    pub fn screen_name(row: Option<&Self>, program: &str) -> Phrase {
        match row {
            Some(row) if row.coming() => phrase!(screen),
            Some(row) => row.label.clone(),
            None => Phrase::as_is(name_as_read(program)),
        }
    }

    /// The group it stands in, as its order, its fold and [`Door::Settings`] know it: in English whoever reads.
    pub fn group_name(&self) -> Option<Words> {
        self.group.as_ref().map(Phrase::english)
    }

    pub fn coming(&self) -> bool {
        self.ships == Ships::Unknown && self.prep != Prep::Settled
    }
}

/// What the view in a network's `sidebar` role names for a place of the shell's, such as what its
/// first window opens beside the app's own help ([`Network::start`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarSays {
    /// The view that says so is still on its way.
    Unread,
    Nothing,
    /// A link path (`view_wire::manifest::starts`), or a route of its own (`manifest::spot`).
    At(String),
}

/// What stands in an empty tab ([`Network::empty_tab`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmptyTab {
    /// The view that says so is still on its way.
    Coming,
    /// The app's own list of the network's programs.
    Programs,
    /// The view in the `sidebar` role, at the page it names for this.
    Page {
        program: &'static str,
        route: String,
    },
}

impl EmptyTab {
    pub fn page(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Page { program, route } => Some((program, route)),
            Self::Coming | Self::Programs => None,
        }
    }
}

fn knows_the_place(listing: &Listing) -> bool {
    super::view::level(&listing.wire) >= wire::OVER_ALL_LEVEL
}

/// Whose view the one in a network's `sidebar` role names for a seat of the shell's, such as what
/// stays over every screen ([`Network::over_all`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarSeats {
    /// The view that says so, or what the one it names knows, is still on its way.
    Unread,
    /// It names none, or one that the network does not list or that cannot sit there.
    Nobody,
    View(&'static str),
}

/// Whether a program ships a view, as its code last said on this network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ships {
    /// None of its code read yet.
    Unknown,
    /// It ships no view.
    Nothing,
    /// It ships a view, drawn, on its way, or failed.
    View,
}

/// How far a program's code has come on this device ([`RailRow::prep`]),
/// least far first. A roster read reads every program's bytes before any is
/// prepared ([`super::seat::read_ahead`]): `Reading` is that first half,
/// `Waiting` and `Working` the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Prep {
    /// Its bytes not read yet (asked for, or coming).
    Reading,
    /// Its bytes here, no loader at its code yet.
    Waiting,
    /// A loader compiling its code.
    Working,
    /// Drawn, compiled, found to ship no view, or failed: nothing more is
    /// coming.
    Settled,
}

impl Prep {
    pub(super) fn of(stage: &Slot) -> Prep {
        match stage {
            Slot::Loading => Prep::Reading,
            Slot::Fetching { received, total } if *total != Some(*received) => Prep::Reading,
            Slot::Fetching { .. } | Slot::Read | Slot::Listed => Prep::Waiting,
            Slot::Compiling => Prep::Working,
            _ => Prep::Settled,
        }
    }
}

fn readiness(slot: &Slot) -> u8 {
    match slot {
        Slot::Ready(_) => 0,
        Slot::Compiled(_) | Slot::Faced => 1,
        Slot::Empty => 2,
        Slot::Failed(_) => 3,
        Slot::Loading | Slot::Fetching { .. } | Slot::Read | Slot::Listed | Slot::Compiling => 4,
    }
}

impl Roster {
    fn rail_among(&self, seats: &Registry, faces: &Faces) -> Vec<RailRow> {
        let _timed = crate::perf::time(crate::perf::Key::Shell, "rail");
        crate::perf::count(crate::perf::Key::Shell, "rail.calls", 1);
        let roles = self.roles();
        let bound = |role: &str| {
            roles
                .as_ref()
                .and_then(|roles| roles.bound(role).ok().map(|name| intern(name)))
        };
        let account = bound(abi::role::PROGRAMS);
        let slotted = bound(crate::runtime::slot::ROLE);
        let programs: Vec<&'static str> = self
            .lock()
            .iter()
            .map(|program| intern(&program.name))
            .filter(|program| Some(*program) != slotted)
            .collect();
        let registry = lock(seats);
        let rows = programs.into_iter().map(|program| {
            let seat = registry
                .iter()
                .filter(|((name, _), _)| *name == program)
                .min_by_key(|((_, instance), seat)| (readiness(&lock(seat).slot), *instance))
                .map(|(_, seat)| lock(seat));
            let note = match seat.as_ref().map(|seat| &seat.slot) {
                Some(Slot::Ready(_) | Slot::Compiled(_) | Slot::Faced | Slot::Empty) => None,
                Some(Slot::Failed(_)) => Some(Note::Failed),
                _ => Some(Note::Loading),
            };
            let prep = seat.as_ref().map_or(Prep::Reading, |seat| seat.prep());
            drop(seat);
            let (ships, listing) = match faces.of(program) {
                Some(Face::View { listing, .. }) => (Ships::View, Some(listing)),
                Some(Face::NoView) => (Ships::Nothing, None),
                None => (Ships::Unknown, None),
            };
            let listing = listing.as_deref();
            let label = label_of(program, listing);
            let (icon, tint, description) = listing.map_or_else(Default::default, |listing| {
                let description = listing.description.clone();
                (listing.icon.clone(), listing.tint, description)
            });
            let named = listing.and_then(|listing| listing.group.clone());
            let group = named.or((Some(program) == account).then_some(phrase!(settings)));
            let places = listing.map(|listing| listing.places.clone());
            let order = listing.and_then(|listing| listing.order);
            let doorless = listing.is_some_and(|listing| listing.doorless);
            let group_name = group.as_ref().map(|group| group.english().to_string());
            let door = match (doorless, group_name.as_deref() == Some(SETTINGS_GROUP)) {
                (true, _) => Door::LinksOnly,
                (false, true) => Door::Settings,
                (false, false) => Door::Rail,
            };
            let place = (group_name, order.unwrap_or(u32::MAX));
            let row = RailRow {
                program,
                label,
                icon,
                tint,
                group,
                description,
                places: places.unwrap_or_default(),
                note,
                ships,
                prep,
                door,
            };
            (place, row)
        });
        let mut rows: Vec<((Option<String>, u32), RailRow)> = rows.collect();
        rows.sort_by(|(one, _), (other, _)| one.cmp(other));
        for members in rows.chunk_by_mut(|((one, _), _), ((next, _), _)| one == next) {
            read_the_group_alike(members.iter_mut().map(|(_, row)| &mut row.group).collect());
        }
        rows.into_iter().map(|(_, row)| row).collect()
    }
}

fn read_the_group_alike(groups: Vec<&mut Option<Phrase>>) {
    let said: Vec<Phrase> = groups.iter().filter_map(|group| (*group).clone()).collect();
    if said.len() > 1 {
        let alike = Phrase::alike(said);
        for group in groups {
            *group = Some(alike.clone());
        }
    }
}

fn spawn_roster_read(
    network: Arc<Network>,
    asked_of: Connection,
    then: impl FnOnce() + Send + 'static,
) -> bool {
    let (on, left) = (network.clone(), asked_of.clone());
    let spawned = rt::task::worker("roster", async move {
        use futures::FutureExt as _;
        let read = std::panic::AssertUnwindSafe(async {
            list_kept(&asked_of, &network.roster, &network.seats).await;
            let read = read_roster(asked_of.clone(), &network.roster, &network.seats).await;
            if let Some(programs) = read {
                network.notifiers.reconcile(&asked_of, &programs);
                network.answerers.reconcile(&asked_of, &programs);
            }
        });
        if read.catch_unwind().await.is_err() {
            let stopped = Failure::Refused(phrase!(read_of_networks_programs_stopped));
            network.notifiers.unlisted(&asked_of, &stopped);
            network.answerers.unlisted(&stopped);
            network.roster.read_failed(&network.seats, stopped);
        }
        then();
    });
    if let Err(error) = &spawned {
        let failure = Failure::Refused(phrase!(no_thread_to_read_programs, error));
        on.notifiers.unlisted(&left, &failure);
        on.answerers.unlisted(&failure);
        on.roster.read_failed(&on.seats, failure);
        tracing::warn!(
            target: "ducktape::app",
            reason = "roster_unread",
            error = %error,
            "no thread to read the node's programs on"
        );
    }
    spawned.is_ok()
}

async fn judge_contents(
    roster: &Roster,
    components: &crate::backend::views::Components,
    programs: &[crate::backend::views::Program],
) {
    let codes = roster.unread(programs, |bound, code| {
        bound.gives_contents.contains_key(code)
    });
    let mut judged = Vec::new();
    components
        .read(
            &codes,
            crate::backend::views::Component::Schema,
            |_, _| {},
            |(code, _), read| match read {
                Ok(Some((section, _))) => {
                    judged.push((code, crate::runtime::artifact::gives_contents(&section)))
                }
                Ok(None) => judged.push((code, false)),
                Err(_) => {}
            },
        )
        .await;
    roster.bound().gives_contents.extend(judged);
}

/// Which id each of `programs` was written as, read once out of its code.
async fn read_ids(
    roster: &Roster,
    components: &crate::backend::views::Components,
    programs: &[crate::backend::views::Program],
) {
    use program::requires;
    let codes = roster.unread(programs, |bound, code| bound.written_as.contains_key(code));
    let stated = |section: &[u8]| requires::read(section).ok().and_then(|stated| stated.id);
    let mut read = Vec::new();
    components
        .read(
            &codes,
            crate::backend::views::Component::Requires,
            |_, _| {},
            |(code, _), section| {
                if let Ok(section) = section {
                    read.push((code, section.and_then(|(section, _)| stated(&section))));
                }
            },
        )
        .await;
    if !read.is_empty() {
        roster.bound().written_as.extend(read);
        rail_moved();
    }
}

pub(super) async fn read_roster(
    asked_of: Connection,
    roster: &Roster,
    registry: &Registry,
) -> Option<Vec<crate::backend::views::Program>> {
    let left = asked_of.clone();
    match programs_read(asked_of, roster, registry).await {
        Ok(programs) => programs,
        Err(_) if left.stale() => None,
        Err((reason, error)) => {
            tracing::warn!(target: "ducktape::app", reason, %error, "the node's programs were not read");
            let failure = Failure::of(error);
            if let Some(network) = left.on.get() {
                network.notifiers.unlisted(&left, &failure);
                network.answerers.unlisted(&failure);
            }
            roster.read_failed(registry, failure);
            None
        }
    }
}

/// What a read of a network's programs answered, or what an earlier one's answer was kept as.
struct Answered {
    programs: Vec<crate::backend::views::Program>,
    roles: Option<crate::backend::views::Roles>,
    renames: Option<Vec<(String, String)>>,
    due: Option<Due>,
}

pub(super) async fn list_kept(asked_of: &Connection, roster: &Roster, registry: &Registry) {
    list_recalled(asked_of, roster, registry).await;
    if !asked_of.stale() {
        roster.bound().recalled = true;
        rail_moved();
    }
}

async fn list_recalled(asked_of: &Connection, roster: &Roster, registry: &Registry) {
    let Some(components) = asked_of.components.as_ref() else {
        return;
    };
    if !roster.lists_nothing_yet() {
        return;
    }
    let Some((kept, of_codes)) = components.recall().await else {
        return;
    };
    let faces = components.recall_faces().await;
    if let Some(network) = asked_of.on.get() {
        network.faces.recall(&asked_of.chain, faces);
    }
    let mut bound = roster.bound();
    bound.gives_contents.extend(of_codes.gives_contents);
    bound.written_as.extend(of_codes.written_as);
    drop(bound);
    let answered = Answered {
        programs: kept.programs,
        roles: kept.roles,
        renames: Some(kept.renames),
        due: None,
    };
    if let Some(loads) = list(asked_of, roster, registry, answered) {
        super::seat::read_ahead(loads);
    }
}

/// The programs `asked_of`'s node lists, put on `roster` and their loads begun; `None` when its node was left meanwhile.
async fn programs_read(
    asked_of: Connection,
    roster: &Roster,
    registry: &Registry,
) -> Result<Option<Vec<crate::backend::views::Program>>, (&'static str, crate::backend::blobs::Fetch)>
{
    let Some(client) = asked_of.client.as_ref() else {
        return Ok(None);
    };
    // Asked before the list, so a change that lands while the list and its sections are read is due at the next block.
    let scheduled =
        crate::backend::views::next_scheduled(client, &asked_of.network, &*asked_of.signer()).await;
    let due = match scheduled {
        Ok(Some(height)) => Due::At(height),
        Ok(None) => Due::Never,
        Err(unreached @ crate::backend::blobs::Fetch::Unreachable(_)) => {
            return Err(("schedule_unreadable", unreached));
        }
        Err(error) => {
            tracing::warn!(
                target: "ducktape::app",
                reason = "schedule_unreadable",
                error = %error,
                "the node's scheduled changes were not read"
            );
            Due::Unknown
        }
    };
    let (network, signer) = (asked_of.network.as_str(), asked_of.signer());
    let listed = async {
        let _read = crate::perf::time(crate::perf::Key::Shell, "roster");
        let listed = crate::backend::views::listed(client, network, &*signer).await;
        listed.map_err(|error| ("roster_unreadable", error))
    };
    // A role is given or taken with no code moved.
    let roles = async {
        let roles = crate::backend::views::roles(client, network, &*signer).await;
        roles.map_err(|error| ("roles_unreadable", error))
    };
    let ((height, programs), roles) = futures::try_join!(listed, roles)?;
    let listed_before = roster.codes();
    let newly_listed = roster.bound().asked_of != Some(asked_of.rev) || *roster.lock() != programs;
    let renames = async {
        if !newly_listed {
            return Ok(None);
        }
        let renames = crate::backend::views::renames(client, network, &*signer, height).await;
        (renames.map(Some)).map_err(|error| ("renames_unreadable", error))
    };
    let of_codes = async {
        let Some(components) = asked_of.components.as_ref() else {
            return Ok(());
        };
        if let Err(error) = components.refresh(&programs, network, &*signer).await {
            return Err(("section_index_unreadable", error));
        }
        futures::join!(
            judge_contents(roster, components, &programs),
            read_ids(roster, components, &programs),
        );
        Ok(())
    };
    let (renames, ()) = futures::try_join!(renames, of_codes)?;
    let answered = Answered {
        programs: programs.clone(),
        roles: Some(roles),
        renames,
        due: Some(due),
    };
    let Some(loads) = list(&asked_of, roster, registry, answered) else {
        return Ok(None);
    };
    super::seat::read_ahead(loads);
    if let Some(components) = &asked_of.components {
        components.keep(roster.kept(), roster.of_codes()).await;
        if newly_listed {
            if let Some(network) = asked_of.on.get() {
                network.faces.keep(&asked_of);
            }
            let codes = programs.iter().map(|program| program.code);
            let listed = listed_before.into_iter().chain(codes).collect();
            let_go_of_unused(components.clone(), listed);
        }
    }
    Ok(Some(programs))
}

fn let_go_of_unused(
    components: Arc<crate::backend::views::Components>,
    listed: std::collections::BTreeSet<abi::BlobId>,
) {
    let in_use = || crate::backend::views::InUse {
        open: (networks().iter())
            .filter_map(|network| Some((network.components()?, network.roster.codes())))
            .collect(),
        app: crate::code::modules()
            .chain(networks().iter().flat_map(|network| network.given_hashes()))
            .collect(),
    };
    drop(rt::task::spawn(async move {
        let stored = crate::backend::views::Stored::now().await;
        let letting_go = rt::task::blocking(move || {
            let runner = &**crate::contract::runner();
            components.let_go_of_unused(stored, listed, in_use, runner)
        });
        let _ = letting_go.await;
    }));
}

fn list(
    asked_of: &Connection,
    roster: &Roster,
    registry: &Registry,
    answered: Answered,
) -> Option<Vec<Load>> {
    let Answered {
        programs,
        roles,
        renames,
        due,
    } = answered;
    let node_since_left = asked_of.stale();
    if node_since_left {
        return None;
    }
    let (first_listing, said) = (!roster.was_read(), roster.list());
    let on = asked_of.on.get();
    let mut registry = lock(registry);
    let mut bound = roster.bound();
    let mut roles_moved = false;
    if let Some(roles) = roles {
        bound.asked_of = due.map(|_| asked_of.rev);
        roles_moved = bound.roles.replace(roles.clone()) != Some(roles);
    }
    let renamed = renames.filter(|renames| *renames != bound.renames);
    if let Some(renames) = &renamed {
        if let Some(network) = &on {
            super::rename_places(&network.places, renames);
        }
        bound.renames.clone_from(renames);
    }
    drop(bound);
    if let Some(renames) = renamed {
        super::notify::carry_permissions(&asked_of.chain, &renames);
    }
    let names: Vec<&'static str> = programs.iter().map(|p| intern(&p.name)).collect();
    for renamed in registry
        .keys()
        .copied()
        .filter(|(program, _)| roster.current(program) != *program)
        .collect::<Vec<_>>()
    {
        if let Some(seat) = registry.remove(&renamed) {
            registry.insert((intern(&roster.current(renamed.0)), renamed.1), seat);
        }
    }
    let given = |program: &str| {
        let network = on.as_ref();
        network.is_some_and(|network| network.given(program).is_some())
    };
    if let Some(network) = &on {
        network
            .faces
            .follow(&asked_of.chain, |program| roster.current(program));
        if due.is_some() {
            network.faces.drop_unlisted(&names);
        }
    }
    if due.is_some() {
        for gone in registry
            .keys()
            .copied()
            .filter(|(program, _)| !names.contains(program))
            .collect::<Vec<_>>()
        {
            if let Some(retired) = registry.get(&gone) {
                lock(retired).retire();
            }
            if gone.1 == 0 && !given(gone.0) {
                registry.remove(&gone);
            }
        }
    }
    let previous = {
        let mut listed = roster.lock();
        if asked_of.stale() {
            return None;
        }
        std::mem::replace(&mut *listed, programs.clone())
    };
    if let Some(due) = due {
        let mut bound = roster.bound();
        bound.due = due;
        bound.listed = Listed::Read;
    }
    let says_otherwise = roles_moved | (roster.list() != said);
    if previous != programs {
        listing_moved();
    } else if says_otherwise {
        rail_moved();
    }
    let mut loads = Vec::new();
    for program in &names {
        if !registry.keys().any(|(name, _)| name == program) {
            registry.insert((*program, 0), Mounted::seat());
        }
    }
    for ((program, _), seat) in registry.iter() {
        let mut locked = lock(seat);
        let code = match locked.is_given {
            true => None,
            false => {
                let Some(listed) = programs.iter().find(|listed| listed.name == *program) else {
                    continue;
                };
                Some((listed.code, listed.bare))
            }
        };
        let same_code = code.is_none_or(|(code, _)| {
            (previous.iter()).any(|old| old.name == *program && old.code == code)
        });
        let asked_of_this_node = locked.generation > 0 && locked.rev == asked_of.rev;
        let digest = code.map(|(code, _)| code_digest(&code));
        if !locked.reload_due(same_code, asked_of_this_node, digest) {
            continue;
        }
        locked.rev = asked_of.rev;
        if first_listing {
            locked.listed();
        }
        let generation = locked.start();
        if !same_code && !locked.slot.loading() {
            locked.replacing = Some((generation, Prep::Reading));
        }
        loads.push(Load {
            program,
            seat: seat.clone(),
            generation,
            asked_of: asked_of.clone(),
            code,
        });
    }
    loads.sort_by_key(|load| names.iter().position(|name| *name == load.program));
    Some(loads)
}

#[cfg(test)]
pub(super) fn rename_for_test(network: &Network, from: &str, to: &str) {
    let asked_of = lock(&network.connection).clone();
    let answered = Answered {
        programs: Vec::new(),
        roles: None,
        renames: Some(vec![(from.to_owned(), to.to_owned())]),
        due: None,
    };
    assert!(list(&asked_of, &network.roster, &network.seats, answered).is_some());
}

/// What a link names, as far as the app can tell without the chain in
/// hand. The `duck://` grammar is shared with the programs repo: this reads it,
/// it does not change it.
#[derive(Debug, PartialEq)]
pub enum Link {
    /// A view on this connection by its short name (`duck://<view>`, or
    /// `duck://<view>/<route>` with the route its view reads).
    View {
        program: &'static str,
        route: Option<String>,
    },
    /// `duck://<chain>/<program>/<tail>`: which chain is for the caller.
    Chain(ducklink::Link),
    /// An `http(s)` page for the system browser, or an email address for the mail app.
    Web(String),
    /// Nothing this app opens.
    Unknown,
}

fn parse_link_among(link: &str, rows: &[RailRow]) -> Link {
    if let Some(program) = local_seat(link, rows) {
        return Link::View {
            program,
            route: None,
        };
    }
    match ducklink::Link::parse(link) {
        Ok(parsed) => Link::Chain(parsed),
        Err(_) if leaves_the_app(link) => Link::Web(link.to_owned()),
        Err(_) => match local_seat_route(link, rows) {
            Some((program, route)) => Link::View {
                program,
                route: Some(route),
            },
            None => Link::Unknown,
        },
    }
}

fn leaves_the_app(link: &str) -> bool {
    let is_a_page = link.starts_with("http://") || link.starts_with("https://");
    is_a_page || wire::methods::mail_address(link).is_some()
}

/// The link to the route `program`'s view shows, or to the program where it named none a link holds.
pub fn link_to(chain: &str, program: &str, showing: Option<&str>) -> Option<String> {
    let route = showing.filter(|route| !route.is_empty());
    let route: Vec<&str> = route.map_or_else(Vec::new, |route| route.split('/').collect());
    ducklink::mint(chain, program, &route).or_else(|| ducklink::mint(chain, program, &[]))
}

/// Whether `link` opens a page of `chain`, and so leads neither onto another network nor into one.
pub(super) fn stays_on(chain: &str, link: &str) -> bool {
    let named = ducklink::Link::parse(link).map(|link| link.chain.to_string());
    let names_another = named.is_ok_and(|named| named != chain);
    let is_of_a_network = link.starts_with("duck://") && !crate::backend::opens_a_network(link);
    is_of_a_network && !names_another
}

fn local_seat_route(link: &str, rows: &[RailRow]) -> Option<(&'static str, String)> {
    let (seat, route) = link.strip_prefix("duck://")?.split_once('/')?;
    let program = local_seat(&format!("duck://{seat}"), rows)?;
    let route = ducklink::tail(route).ok()?.join("/");
    valid_route(&route).then_some((program, route))
}

/// A DECODED route a link may hand a view (`host.route`): at most 256 bytes
/// of `/`-separated segments, each nonempty, not `.` or `..`, and free of
/// control characters. The link spelled it percent-encoded; `ducklink`
/// decoded it.
pub fn valid_route(route: &str) -> bool {
    !route.is_empty()
        && route.len() <= 256
        && !route.contains(char::is_control)
        && route
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn local_seat(link: &str, rows: &[RailRow]) -> Option<&'static str> {
    let name = link.strip_prefix("duck://")?;
    if name.is_empty()
        || !name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
    {
        return None;
    }
    if let Some(row) = rows
        .iter()
        .find(|row| row.program == name && row.ships != Ships::Nothing)
    {
        return Some(row.program);
    }
    let mut owned = rows
        .iter()
        .filter(|row| row.ships != Ships::Nothing && named(row.program) == name);
    if let Some(first) = owned.next() {
        let alone = owned.next().is_none();
        if alone {
            return Some(first.program);
        }
    }
    let mut matches = rows.iter().filter(|row| {
        let is_drawn = row.ships != Ships::Nothing && row.note.is_none();
        is_drawn && row.label.english().to_lowercase() == name
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first.program)
}

#[cfg(test)]
mod local_link_tests {
    use super::*;

    #[test]
    fn short_links_resolve_ids_and_unique_ready_labels() {
        let mut rows = vec![RailRow {
            program: "catalog",
            label: Phrase::as_is("Preferences"),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note: None,
            ships: Ships::View,
            prep: Prep::Settled,
            door: Door::Rail,
        }];
        assert_eq!(local_seat("duck://catalog", &rows), Some("catalog"));
        assert_eq!(local_seat("duck://preferences", &rows), Some("catalog"));
        for link in [
            "duck://",
            "duck://Preferences",
            "duck://network-abcd1234/preferences",
            "duck://preferences?x",
            "https://preferences",
        ] {
            assert_eq!(local_seat(link, &rows), None);
        }
        assert_eq!(
            local_seat_route("duck://catalog/tx/00ff", &rows),
            Some(("catalog", "tx/00ff".into()))
        );
        assert_eq!(
            local_seat_route("duck://preferences/a.b_c-D", &rows),
            Some(("catalog", "a.b_c-D".into()))
        );
        for link in [
            "duck://catalog/",
            "duck://catalog/tx//00ff",
            "duck://catalog/../x",
            "duck://catalog/tx?x",
            "duck://unknown/tx/00ff",
        ] {
            assert_eq!(local_seat_route(link, &rows), None, "{link}");
        }
        assert!(valid_route(&"a".repeat(256)));
        assert!(!valid_route(&"a".repeat(257)));
        rows.push(RailRow {
            program: "other",
            label: Phrase::as_is("Preferences"),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note: None,
            ships: Ships::View,
            prep: Prep::Settled,
            door: Door::Rail,
        });
        assert_eq!(local_seat("duck://preferences", &rows), None);
        rows[1].ships = Ships::Nothing;
        assert_eq!(local_seat("duck://preferences", &rows), Some("catalog"));
        rows[0].note = Some(Note::Loading);
        assert_eq!(local_seat("duck://preferences", &rows), None);
    }

    #[test]
    fn a_short_link_names_an_owner_name_program_by_its_name_while_it_is_the_one() {
        let shown = |program: &'static str| RailRow {
            program,
            label: Phrase::as_is("Shown"),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note: Some(Note::Loading),
            ships: Ships::View,
            prep: Prep::Reading,
            door: Door::Rail,
        };
        let mut rows = vec![shown("owner/named")];
        assert_eq!(local_seat("duck://named", &rows), Some("owner/named"));
        assert_eq!(
            local_seat_route("duck://named/room/1", &rows),
            Some(("owner/named", "room/1".into()))
        );
        rows.push(shown("named"));
        assert_eq!(
            local_seat("duck://named", &rows),
            Some("named"),
            "its own id first"
        );
        rows[1] = shown("other/named");
        assert_eq!(
            local_seat("duck://named", &rows),
            None,
            "two owners name it"
        );
        assert_eq!(named("owner/named"), "named");
        assert_eq!(named("named"), "named");
        assert_ne!(
            slug("alice/b-c"),
            slug("alice-b/c"),
            "a hyphen keeps them apart"
        );
        assert_ne!(
            slug("alice/b-c"),
            slug("alice-b-c"),
            "an owner keeps them apart"
        );
        assert_eq!(slug("named"), "named", "a bare id is itself");
    }

    #[test]
    fn a_link_to_a_renamed_program_names_its_new_name_on_its_own_chain_alone() {
        let network = Network::new();
        network.bind_for_test("testkit#0a1b2c3d");
        let roster = Roster::listing(&["ducktape-industries/arcade"]);
        roster.renamed(vec![(
            "arcade".to_owned(),
            "ducktape-industries/arcade".to_owned(),
        )]);
        let program = |link: &str| match network.parse_link(&roster, link) {
            Link::Chain(parsed) => parsed.program,
            other => panic!("{other:?}"),
        };
        let here = ducklink::mint("testkit#0a1b2c3d", "arcade", &["versus"]).unwrap();
        let there = ducklink::mint("elsewhere#0a1b2c3d", "arcade", &["versus"]).unwrap();
        let named = ducklink::mint("testkit#0a1b2c3d", "chat", &["room"]).unwrap();
        assert_eq!(program(&here), "ducktape-industries/arcade");
        assert_eq!(program(&there), "arcade");
        assert_eq!(program(&named), "chat");
    }

    #[test]
    fn a_link_names_the_program_its_id_was_written_for_on_its_own_chain_alone() {
        let network = Network::new();
        network.bind_for_test("testkit#0a1b2c3d");
        let roster = Roster::listing(&["forge"]);
        roster.written_for_test("forge", "ducktape-industries/forge");
        let program = |chain: &str| {
            let link = ducklink::mint(chain, "ducktape-industries/forge", &["project"]).unwrap();
            match network.parse_link(&roster, &link) {
                Link::Chain(parsed) => parsed.program,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(program("testkit#0a1b2c3d"), "forge");
        assert_eq!(program("elsewhere#0a1b2c3d"), "ducktape-industries/forge");
    }

    #[test]
    fn a_link_reads_as_one_thing() {
        let rows = [RailRow {
            program: "catalog",
            label: Phrase::as_is("Preferences"),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note: None,
            ships: Ships::View,
            prep: Prep::Settled,
            door: Door::Rail,
        }];
        let view = |route: Option<&str>| Link::View {
            program: "catalog",
            route: route.map(str::to_owned),
        };
        assert_eq!(parse_link_among("duck://catalog", &rows), view(None));
        assert_eq!(parse_link_among("duck://preferences", &rows), view(None));
        assert_eq!(
            parse_link_among("duck://catalog/tx/00ff", &rows),
            view(Some("tx/00ff"))
        );
        assert!(matches!(
            parse_link_among("duck://testkit-0a1b2c3d/chat/tx/00ff", &rows),
            Link::Chain(link) if link.program == "chat"
        ));
        assert_eq!(
            parse_link_among("https://ducktape.dev/x", &rows),
            Link::Web("https://ducktape.dev/x".into())
        );
        assert_eq!(
            parse_link_among("mailto:mina@example.com", &rows),
            Link::Web("mailto:mina@example.com".into())
        );
        let begun = "mailto:mina@example.com?body=x";
        for link in ["ftp://x", "duck://unknown/../x", "catalog", begun] {
            assert_eq!(parse_link_among(link, &rows), Link::Unknown, "{link}");
        }
    }

    #[test]
    fn a_route_is_delivered_decoded() {
        let rows = [RailRow {
            program: "catalog",
            label: Phrase::as_is("Preferences"),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note: None,
            ships: Ships::View,
            prep: Prep::Settled,
            door: Door::Rail,
        }];
        for name in ["forge:web:3", "보고서 #1", "a b"] {
            let link = ducklink::mint("testkit#0a1b2c3d", "chat", &[name, "42"]).unwrap();
            let Link::Chain(parsed) = parse_link_among(&link, &rows) else {
                panic!("{link}");
            };
            let route = parsed.tail.join("/");
            assert_eq!(route, format!("{name}/42"));
            assert!(valid_route(&route), "{route}");
            let short = link.replacen("testkit-0a1b2c3d/chat", "catalog", 1);
            assert_eq!(
                parse_link_among(&short, &rows),
                Link::View {
                    program: "catalog",
                    route: Some(route)
                },
                "{short}"
            );
        }
        assert!(link_to_catalog("duck://catalog/forge%3Aweb%3A3", &rows));
        for broken in [
            "duck://catalog/forge%3aweb",
            "duck://catalog/forge%3",
            "duck://catalog/%ZZ",
            "duck://catalog/a%2Fb",
            "duck://catalog/a%0Ab",
            "duck://catalog/forge:web",
        ] {
            assert!(!link_to_catalog(broken, &rows), "{broken}");
        }
        assert!(!valid_route("a\u{7f}b"), "a control character");
        assert!(!valid_route(&"보".repeat(86)), "258 decoded bytes");
    }

    fn link_to_catalog(link: &str, rows: &[RailRow]) -> bool {
        matches!(
            parse_link_among(link, rows),
            Link::View { route: Some(_), .. }
        )
    }
}

#[cfg(test)]
mod rail_tests {
    use super::*;

    #[test]
    fn unmounted_program_is_loading_not_a_bare_id() {
        let program = "rail-tests-unmounted";
        let row = Network::new()
            .rail(&Roster::listing(&[program]))
            .into_iter()
            .find(|row| row.program == program)
            .expect("listed program appears in the rail");
        assert_eq!(row.label, Phrase::as_is("Rail tests unmounted"));
        assert_eq!(row.note, Some(Note::Loading));
        assert_eq!(
            row.ships,
            Ships::Unknown,
            "whether it ships a view is not known yet"
        );
        assert_eq!(row.prep, Prep::Reading, "no seat yet: its bytes not read");
    }

    #[test]
    fn the_programs_roles_view_and_the_settings_group_list_in_settings() {
        let (account, other) = ("rail-tests-programs-role", "rail-tests-other");
        let roster = Roster::listing(&[account, other]);
        roster.bind(Some(abi::Roles::from_iter([(
            abi::role::PROGRAMS,
            account,
        )])));
        let rows = Network::new().rail(&roster);
        let row = |name: &str| rows.iter().find(|row| row.program == name).expect("listed");
        let group = row(account).group_name();
        assert_eq!(group.as_deref(), Some(SETTINGS_GROUP));
        assert_eq!(row(account).door, Door::Settings);
        assert_eq!(row(other).door, Door::Rail);
    }

    #[test]
    fn a_new_window_opens_what_the_sidebars_view_names_once_it_is_read() {
        const SIDEBAR: &str = "rail-tests-sidebar";
        let network = Network::new();
        let roster = Roster::listing(&[SIDEBAR]);
        let start = || network.start(&roster);
        assert_eq!(start(), SidebarSays::Nothing, "nothing holds the role");
        roster.bind(Some(abi::Roles::from_iter([(slot::ROLE, SIDEBAR)])));
        assert_eq!(start(), SidebarSays::Unread);
        let says = |starts: Option<&str>| Listing {
            starts: starts.map(str::to_owned),
            ..Default::default()
        };
        network
            .faces
            .wear_for_test(SIDEBAR, Some(says(Some("@a/rooms"))));
        assert_eq!(start(), SidebarSays::At("@a/rooms".into()));
        network.faces.wear_for_test(SIDEBAR, Some(says(None)));
        assert_eq!(
            start(),
            SidebarSays::Nothing,
            "a sidebar from before the line"
        );
        network.faces.wear_for_test(SIDEBAR, None);
        assert_eq!(start(), SidebarSays::Nothing, "it ships no view");
    }

    #[test]
    fn the_notices_are_listed_by_the_view_the_sidebar_names_where_the_network_has_it() {
        const SIDEBAR: &str = "rail-tests-notices-sidebar";
        const NOTICES: &str = "rail-tests/notices";
        const CARRIED: &str = crate::backend::notices_view::NAME;
        let network = Network::new();
        let (with, without) = (
            Roster::listing(&[SIDEBAR, NOTICES]),
            Roster::listing(&[SIDEBAR]),
        );
        let put_up = Roster::listing(&[SIDEBAR]);
        put_up.list_for_test(crate::backend::views::Program {
            name: "notices".into(),
            code: abi::BlobId::Sha256([7; 32]),
            bare: false,
        });
        put_up.written_for_test("notices", NOTICES);
        assert_eq!(network.notices(&with), Some(CARRIED), "no sidebar");
        for roster in [&with, &without, &put_up] {
            roster.bind(Some(abi::Roles::from_iter([(slot::ROLE, SIDEBAR)])));
        }
        assert_eq!(network.notices(&with), None, "its sidebar is not read yet");
        let says = |notices: Option<&str>| Listing {
            notices: notices.map(str::to_owned),
            ..Default::default()
        };
        (network.faces).wear_for_test(SIDEBAR, Some(says(Some("@rail-tests/notices"))));
        assert_eq!(network.notices(&with), Some(NOTICES));
        assert_eq!(network.notices(&without), Some(CARRIED), "it lists no such");
        assert_eq!(network.notices(&put_up), Some("notices"), "by another name");
        network.faces.wear_for_test(SIDEBAR, Some(says(None)));
        assert_eq!(network.notices(&with), Some(CARRIED), "an older sidebar");
    }

    #[test]
    fn what_stays_over_every_screen_is_the_view_the_sidebar_names_or_nothing() {
        const SIDEBAR: &str = "rail-tests-over-all-sidebar";
        const PLAYER: &str = "rail-tests/player";
        let network = Network::new();
        let (with, without) = (
            Roster::listing(&[SIDEBAR, PLAYER]),
            Roster::listing(&[SIDEBAR]),
        );
        assert_eq!(network.over_all(&with), SidebarSeats::Nobody, "no sidebar");
        for roster in [&with, &without] {
            roster.bind(Some(abi::Roles::from_iter([(slot::ROLE, SIDEBAR)])));
        }
        assert_eq!(network.over_all(&with), SidebarSeats::Unread);
        let says = |over_all: Option<&str>| Listing {
            over_all: over_all.map(str::to_owned),
            ..Default::default()
        };
        (network.faces).wear_for_test(SIDEBAR, Some(says(Some("@rail-tests/player"))));
        assert_eq!(network.over_all(&with), SidebarSeats::Unread, "its code");
        let built_at = |level: u32| Listing {
            wire: level.to_string(),
            ..Default::default()
        };
        let before_the_place = built_at(wire::OVER_ALL_LEVEL - 1);
        network
            .faces
            .wear_for_test(PLAYER, Some(before_the_place.clone()));
        assert_eq!(
            network.over_all(&with),
            SidebarSeats::Nobody,
            "it would cover every screen with its page"
        );
        network
            .faces
            .wear_for_test(PLAYER, Some(built_at(wire::OVER_ALL_LEVEL)));
        assert_eq!(network.over_all(&with), SidebarSeats::View(PLAYER));
        network.faces.wear_for_test(PLAYER, Some(before_the_place));
        assert_eq!(network.over_all(&with), SidebarSeats::Nobody, "put back");
        network.faces.wear_for_test(PLAYER, None);
        assert_eq!(network.over_all(&with), SidebarSeats::Nobody, "no view");
        assert_eq!(
            network.over_all(&without),
            SidebarSeats::Nobody,
            "it lists no such"
        );
        network.faces.wear_for_test(SIDEBAR, Some(says(None)));
        assert_eq!(
            network.over_all(&with),
            SidebarSeats::Nobody,
            "a sidebar from before the line"
        );
    }

    #[test]
    fn an_empty_tab_shows_the_page_the_sidebar_names_or_the_programs() {
        const SIDEBAR: &str = "rail-tests-new-tab-sidebar";
        let network = Network::new();
        let roster = Roster::listing(&[SIDEBAR]);
        let empty_tab = || network.empty_tab(&roster);
        assert_eq!(empty_tab(), EmptyTab::Programs, "no sidebar");
        roster.bind(Some(abi::Roles::from_iter([(slot::ROLE, SIDEBAR)])));
        assert_eq!(empty_tab(), EmptyTab::Coming);
        let says = |new_tab: Option<&str>| Listing {
            new_tab: new_tab.map(str::to_owned),
            ..Default::default()
        };
        (network.faces).wear_for_test(SIDEBAR, Some(says(Some("start"))));
        assert_eq!(empty_tab().page(), Some((SIDEBAR, "start")));
        network.faces.wear_for_test(SIDEBAR, Some(says(None)));
        let before_the_line = empty_tab();
        assert_eq!(before_the_line, EmptyTab::Programs);
    }

    #[test]
    fn a_view_with_no_door_of_its_own_stays_on_the_rail_and_a_link_opens_it() {
        let (doorless, settings) = ("rail-tests-doorless", "rail-tests-doorless-settings");
        let listing = |group: Option<&str>| Listing {
            name: Phrase::as_is("Conversations"),
            group: group.map(|group| Phrase::as_is(group.to_owned())),
            doorless: true,
            ..Default::default()
        };
        let network = Network::new();
        let faces = &network.faces;
        faces.wear_for_test(doorless, Some(listing(None)));
        faces.wear_for_test(settings, Some(listing(Some(SETTINGS_GROUP))));
        let roster = Roster::listing(&[doorless, settings]);
        let rows = network.rail(&roster);
        let row = |name: &str| rows.iter().find(|row| row.program == name).expect("listed");
        assert_eq!(row(doorless).door, Door::LinksOnly);
        assert_eq!(row(doorless).ships, Ships::View);
        assert_eq!(
            row(settings).door,
            Door::LinksOnly,
            "no door of its own outweighs the Settings group"
        );
        assert!(matches!(
            network.parse_link(&roster, &format!("duck://{doorless}")),
            Link::View { program, route: None } if program == doorless
        ));
    }

    #[test]
    fn the_sidebar_roles_program_is_the_slots_and_never_a_rail_tab() {
        let (sidebar, other) = ("rail-tests-sidebar-role", "rail-tests-beside-sidebar");
        let roster = Roster::listing(&[sidebar, other]);
        roster.bind(Some(abi::Roles::from_iter([(
            crate::runtime::slot::ROLE,
            sidebar,
        )])));
        let rows = Network::new().rail(&roster);
        assert!(rows.iter().all(|row| row.program != sidebar));
        assert!(rows.iter().any(|row| row.program == other));
        assert!(roster.lists(sidebar), "still listed, so the slot seats it");
    }

    #[test]
    fn an_owner_name_program_is_named_by_its_name_until_its_manifest_names_it() {
        let program = "rail-tests/owner-named";
        let row = Network::new()
            .rail(&Roster::listing(&[program]))
            .into_iter()
            .find(|row| row.program == program)
            .expect("listed program appears in the rail");
        assert_eq!(row.label, Phrase::as_is("Owner named"));
        assert_eq!(
            RailRow::screen_name(Some(&row), program).english(),
            "Screen"
        );
        assert_eq!(row.note, Some(Note::Loading));
    }

    #[test]
    fn a_row_ships_what_its_program_last_said_and_stands_where_its_seat_does() {
        let program = "rail-tests-pending";
        let seat = Mounted::seat();
        let network = Network::new();
        lock(&network.seats).insert((program, 0), seat.clone());
        let row = |slot| {
            lock(&seat).slot = slot;
            let row = network.rail(&Roster::listing(&[program])).remove(0);
            (row.ships, row.note, row.prep)
        };
        let fetched = |received| Slot::Fetching {
            received,
            total: Some(2),
        };
        let stopped = || Slot::Failed(Failure::Refused(noded_client::words::own("x")));
        let (loading, failed) = (Some(Note::Loading), Some(Note::Failed));
        assert_eq!(row(fetched(1)), (Ships::Unknown, loading, Prep::Reading));
        assert_eq!(row(fetched(2)), (Ships::Unknown, loading, Prep::Waiting));
        assert_eq!(row(stopped()), (Ships::Unknown, failed, Prep::Settled));
        network.faces.wear_for_test(program, None);
        assert_eq!(row(Slot::Loading), (Ships::Nothing, loading, Prep::Reading));
        assert_eq!(row(Slot::Empty), (Ships::Nothing, None, Prep::Settled));
        let forge = Listing {
            name: Phrase::as_is("Forge"),
            ..Default::default()
        };
        network.faces.wear_for_test(program, Some(forge));
        assert_eq!(row(Slot::Loading), (Ships::View, loading, Prep::Reading));
        assert_eq!(row(Slot::Listed), (Ships::View, loading, Prep::Waiting));
        assert_eq!(row(stopped()), (Ships::View, failed, Prep::Settled));
        let label = network.rail(&Roster::listing(&[program])).remove(0).label;
        let kept = Phrase::as_is("Forge");
        assert_eq!(label, kept, "a view failed since keeps its name");
    }

    #[test]
    fn the_rail_lists_the_ordered_views_then_the_rest_then_each_group_by_name() {
        let listed = |order: Option<u32>, group: Option<&str>| Listing {
            name: Phrase::as_is("Listed"),
            order,
            group: group.map(|group| Phrase::as_is(group.to_owned())),
            ..Default::default()
        };
        let faces = [
            ("rail-order-more", listed(None, Some("More"))),
            ("rail-order-second", listed(Some(2), None)),
            ("rail-order-loose", listed(None, None)),
            ("rail-order-monitor", listed(None, Some("Monitor"))),
            ("rail-order-first", listed(Some(1), None)),
        ];
        let network = Network::new();
        for (program, listing) in faces {
            network.faces.wear_for_test(program, Some(listing));
        }
        let roster = Roster::listing(&[
            "rail-order-more",
            "rail-order-second",
            "rail-order-loose",
            "rail-order-monitor",
            "rail-order-first",
        ]);
        let rail: Vec<&str> = network
            .rail(&roster)
            .into_iter()
            .map(|row| row.program)
            .collect();
        assert_eq!(
            rail,
            [
                "rail-order-first",
                "rail-order-second",
                "rail-order-loose",
                "rail-order-monitor",
                "rail-order-more",
            ]
        );
    }

    #[test]
    fn a_group_goes_by_its_english_name_and_reads_as_the_first_view_that_translates_it() {
        let listed = |order: u32, group: Phrase| Listing {
            name: Phrase::as_is("Listed"),
            order: Some(order),
            group: Some(group),
            ..Default::default()
        };
        let monitor = |korean: &str| shown_for_test("Monitor", korean);
        let faces = [
            ("rail-group-untold", listed(1, Phrase::as_is("Monitor"))),
            ("rail-group-told", listed(2, monitor("모니터링"))),
            ("rail-group-otherwise", listed(3, monitor("감시"))),
            ("rail-group-alone", listed(1, Phrase::as_is("Added"))),
        ];
        let network = Network::new();
        let programs = faces.each_ref().map(|(program, _)| *program);
        for (program, listing) in faces {
            network.faces.wear_for_test(program, Some(listing));
        }
        let rail = network.rail(&Roster::listing(&programs)).into_iter();
        let groups: Vec<_> = rail
            .map(|row| {
                let group = row.group.unwrap_or_default();
                let said = [Tongue::ENGLISH, Tongue::brought("ko")].map(|t| group.said(t));
                (row.program, said.map(String::from))
            })
            .collect();
        let monitor = ["Monitor", "모니터링"].map(str::to_owned);
        assert_eq!(
            groups,
            [
                ("rail-group-alone", ["Added"; 2].map(str::to_owned)),
                ("rail-group-untold", monitor.clone()),
                ("rail-group-told", monitor.clone()),
                ("rail-group-otherwise", monitor),
            ]
        );
    }

    #[test]
    fn a_row_wears_its_programs_face_at_every_stage_of_its_seat() {
        let program = "rail-tests-listed";
        let listing = Listing {
            name: shown_for_test("Listed view", "실린 화면"),
            icon: "icons/hammer.svg".into(),
            tint: Tint::Orange,
            description: shown_for_test("What it does", "하는 일"),
            ..Default::default()
        };
        let seat = Mounted::seat();
        let network = Network::new();
        network.faces.wear_for_test(program, Some(listing));
        lock(&network.seats).insert((program, 0), seat.clone());
        let row = |slot: Slot| {
            lock(&seat).slot = slot;
            network
                .rail(&Roster::listing(&[program]))
                .into_iter()
                .find(|row| row.program == program)
                .expect("listed program appears in the rail")
        };
        let loading = Some(Note::Loading);
        let stages = [
            (Slot::Loading, loading),
            (Slot::Listed, loading),
            (Slot::Compiling, loading),
            (Slot::Compiled(ViewCode::for_test("", "", 320)), None),
        ];
        for (stage, note) in stages {
            let row = row(stage);
            assert_eq!(
                (row.label, row.icon.as_str(), row.tint, row.description),
                (
                    shown_for_test("Listed view", "실린 화면"),
                    "icons/hammer.svg",
                    Tint::Orange,
                    shown_for_test("What it does", "하는 일")
                )
            );
            assert_eq!(row.note, note);
        }
    }

    #[test]
    fn a_program_with_two_seats_stands_where_its_readiest_does() {
        let program = "rail-tests-two-seats";
        let compiled = Mounted::seat();
        lock(&compiled).slot = Slot::Compiled(ViewCode::for_test("Nodes", "", 320));
        let instances = 1..=16u64;
        let network = Network::new();
        {
            let mut seats = lock(&network.seats);
            for instance in instances {
                seats.insert((program, instance), Mounted::seat());
            }
            seats.insert((program, 9), compiled);
        }
        let roster = Roster::listing(&[program]);
        let rows: Vec<RailRow> = (0..8)
            .flat_map(|_| network.rail(&roster))
            .filter(|row| row.program == program)
            .collect();
        assert_eq!(rows.len(), 8);
        for row in rows {
            assert_eq!(row.note, None);
        }
    }

    #[test]
    fn a_view_only_entry_is_a_rail_row_and_a_short_link() {
        let view = abi::BlobId::Sha256([7; 32]);
        let roster = Roster::default();
        roster.lock().push(crate::backend::views::Program {
            name: "studio/events".into(),
            code: view,
            bare: true,
        });
        let network = Network::new();
        assert!(
            network
                .rail(&roster)
                .iter()
                .any(|row| row.program == "studio/events")
        );
        assert_eq!(
            network.parse_link(&roster, "duck://events"),
            Link::View {
                program: "studio/events",
                route: None
            }
        );
        assert_eq!(roster.code("studio/events"), Some((view, true)));
        let link = "duck://events/block/7";
        assert_eq!(
            network.parse_link(&roster, link),
            Link::View {
                program: "studio/events",
                route: Some("block/7".into())
            }
        );
        roster.lock().clear();
        assert_eq!(network.parse_link(&roster, "duck://events"), Link::Unknown);
        assert_eq!(network.parse_link(&roster, link), Link::Unknown);
    }
}

#[cfg(test)]
mod visit_tests {
    use super::*;

    fn link(peer: Option<u64>, closed: bool) -> crosspond::Link {
        crosspond::Link {
            network: [7; 32],
            peer,
            name: "there".into(),
            epoch_length: 10,
            trusted: 0,
            header: None,
            next_in: 1,
            next_out: 1,
            refused: None,
            closed,
            validators: Vec::new(),
        }
    }

    #[test]
    fn a_guest_goes_only_over_an_open_link_the_other_end_confirmed() {
        assert_eq!(confirmed_peer(&link(Some(4), false)), Some(4));
        assert_eq!(
            confirmed_peer(&link(None, false)),
            None,
            "a link the other end has not joined names no account there"
        );
        assert_eq!(
            confirmed_peer(&link(Some(4), true)),
            None,
            "a closed link carries nothing"
        );
    }
}

/// A node that hangs up on every request and says so: one a reader could not ask.
#[cfg(test)]
pub(super) fn hanging_up() -> (crate::backend::RpcClient, std::sync::mpsc::Receiver<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let node = format!("http://{}", listener.local_addr().unwrap());
    let (tell, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            drop(stream);
            let _ = tell.send(());
        }
    });
    (crate::backend::RpcClient::new(node), asked)
}

#[cfg(test)]
impl Network {
    pub(crate) fn on_a_node(&self) -> u64 {
        let (node, _) = hanging_up();
        let seat = crate::backend::KeySeats::default().of("on-a-node#1", "on-a-node");
        rt::task::handle().block_on(async { self.take(&node, &seat, false).rev })
    }

    pub(crate) async fn let_go(self: Arc<Self>) {
        let mut reached = self.reached.subscribe();
        drop(self);
        while reached.changed().await.is_ok() {}
    }
}

#[cfg(test)]
pub(super) fn asked(node: &std::sync::mpsc::Receiver<()>, which: &str) {
    node.recv()
        .unwrap_or_else(|_| panic!("{which} was not asked"));
}

#[cfg(test)]
mod network_tests {
    use super::*;
    use crate::backend::blobs::Fetch;

    #[tokio::test]
    async fn a_read_its_node_could_not_answer_is_asked_again_each_time_the_network_is_reached() {
        let network = Network::new();
        let asks = std::cell::RefCell::new(Vec::new());
        let on = On::of(&network);
        let mut reading = Box::pin(on.asked(|client| {
            asks.borrow_mut().push(client.is_some());
            let answer = match asks.borrow().len() {
                1..=2 => Err(Fetch::Unreachable(noded_client::words::own("no route"))),
                _ => Err(Fetch::NotHeld),
            };
            std::future::ready(answer)
        }));
        let waits = futures::poll!(&mut reading).is_pending();
        assert!(waits, "a node that was not reached is no answer");
        network.head_reached(7);
        assert!(futures::poll!(&mut reading).is_pending(), "still unreached");
        let client = crate::backend::rpc_client("http://127.0.0.1:9");
        let seat = crate::backend::KeySeats::default().of("again#1", "again");
        network.take(&client, &seat, false);
        let answered: Result<(), Fetch> = reading.await;
        assert!(
            matches!(answered, Err(Fetch::NotHeld)),
            "what a node says ends it"
        );
        assert_eq!(*asks.borrow(), [false, false, true]);
    }

    #[tokio::test]
    async fn a_read_waiting_for_a_network_that_went_ends() {
        let network = Network::new();
        let on = On::of(&network);
        let unreached = || {
            std::future::ready(Err(Fetch::Unreachable(noded_client::words::own(
                "no route",
            ))))
        };
        let mut reading = Box::pin(on.asked(|_| unreached()));
        assert!(futures::poll!(&mut reading).is_pending());
        drop(network);
        let answered: Result<(), Fetch> = reading.await;
        assert!(matches!(answered, Err(Fetch::Unreachable(_))));
    }

    #[tokio::test]
    async fn leaving_one_network_stales_only_its_own_work() {
        let (a, b) = (Network::new(), Network::new());
        let client = crate::backend::rpc_client("http://127.0.0.1:9");
        let on_a = a.take(
            &client,
            &crate::backend::KeySeats::default().of("a#1", "a"),
            false,
        );
        let on_b = b.take(
            &client,
            &crate::backend::KeySeats::default().of("b#1", "b"),
            false,
        );
        assert!(!on_a.stale() && !on_b.stale());
        a.disconnected();
        assert!(on_a.stale(), "a's own work is refused once it left");
        assert!(!on_b.stale(), "b's is not");
        assert_eq!(on_b.current().chain, "b#1");
        b.let_go().await;
        assert!(on_b.stale(), "a network let go stales its work");
    }

    #[test]
    fn what_a_device_opened_is_kept_by_chain_and_follows_a_rename() {
        let [here, there] = [[1; 32], [2; 32]].map(|genesis| {
            let node = crate::backend::RecentEndpoint {
                url: format!("http://opened-{}", genesis[0]),
                network: "opened".into(),
                genesis: Some(genesis),
                ..Default::default()
            };
            crate::backend::note_endpoint(node, None);
            crate::runtime::chain_named("opened", &genesis)
        });
        let first = Network::new();
        first.opens("opened-tests-early");
        assert!(crate::backend::load_opened(&here).is_empty());
        first.bind_for_test(&here);
        first.recall_opened(&here);
        first.opens("opened-tests-later");
        let (again, elsewhere) = (Network::new(), Network::new());
        again.recall_opened(&here);
        elsewhere.recall_opened(&there);
        for program in ["opened-tests-early", "opened-tests-later"] {
            assert!(again.opened_here(program), "{program} was forgotten");
            assert!(!elsewhere.opened_here(program));
        }
        assert!(!again.opened_here("opened-tests-never"));
        let renames = vec![("opened-tests-early".into(), "opened-tests-moved".into())];
        again.roster.renamed(renames);
        assert!(again.opened_here("opened-tests-moved"));
    }

    #[test]
    fn each_network_holds_its_own_seats() {
        let program = "network-tests-seats";
        let (network, other) = (Network::new(), Network::new());
        let seat = crate::runtime::seat::mounted(&network, program, 7);
        assert!(lock(&network.seats).contains_key(&(program, 7)));
        assert!(
            lock(&other.seats).is_empty(),
            "another network holds no seat of it"
        );
        drop(seat);
        crate::runtime::seat::let_go(&network, program, 7);
        assert!(lock(&network.seats).is_empty());
    }

    #[test]
    fn a_route_reaches_only_its_own_networks_seat() {
        let program = "network-tests-route";
        let (a, b) = (Network::new(), Network::new());
        let on_a = crate::runtime::seat::mounted(&a, program, 8);
        let on_b = crate::runtime::seat::mounted(&b, program, 8);
        let woken_a = lock(&on_a).wake.subscribe();
        let woken_b = lock(&on_b).wake.subscribe();
        crate::runtime::route_to(&b, program, 8, "room/1".into());
        assert!(woken_b.has_changed().unwrap(), "the route woke no seat");
        assert!(
            !woken_a.has_changed().unwrap(),
            "the route woke the other network's seat"
        );
        assert_eq!(crate::runtime::take_route(&a, program, 8), None);
        let routed = crate::runtime::take_route(&b, program, 8);
        assert_eq!(routed.as_deref(), Some("room/1"));
        crate::runtime::seat::let_go(&a, program, 8);
        crate::runtime::seat::let_go(&b, program, 8);
    }

    #[test]
    fn a_retry_reloads_only_its_own_networks_seat() {
        let program = "network-tests-retry";
        let (a, b) = (Network::new(), Network::new());
        let on_a = crate::runtime::seat::mounted(&a, program, 9);
        let on_b = crate::runtime::seat::mounted(&b, program, 9);
        let generation = |seat: &Arc<Mutex<Mounted>>| lock(seat).generation;
        let (was_a, was_b) = (generation(&on_a), generation(&on_b));
        crate::runtime::seat::retry(&b, program, 9);
        assert!(generation(&on_b) > was_b, "the retry reloaded nothing");
        assert_eq!(
            generation(&on_a),
            was_a,
            "the retry reloaded the other network's seat"
        );
        crate::runtime::seat::let_go(&a, program, 9);
        crate::runtime::seat::let_go(&b, program, 9);
    }
}

#[cfg(test)]
mod tests;
