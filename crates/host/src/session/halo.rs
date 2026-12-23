//! This computer's halo on one network: the run the shell keeps for it, as its steps tell it, and what its owner rules
//! for it on chain, read again at each write of the halo program: this owner's switches, another device's, a node reached
//! again.

use ducktape_founding::Unanswered;
use ducktape_locale::{Phrase, Tongue, phrase};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::{Context, Entity, Subscription, Task};
use serde_json::{Value, json};

use super::{Account, Known, Session, spawn_on_runtime};
use crate::backend::RpcClient;
use crate::backend::founding::Seat;
use crate::contract::{HaloAsked, HaloEnd, HaloServing, HaloStop, HaloTold};

const HALO: &str = "halo";
const SHELL: &str = "shell";
const PAGE: u64 = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Run {
    #[default]
    Off,
    Starting,
    Listed,
    Stopped(HaloStop),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub id: u64,
    pub by_owner: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hosted {
    pub program: String,
    pub slot: Option<Slot>,
}

/// Why the halo program did not say, or do, what was asked of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No node answered: the log has the transport's own words.
    Unreached,
    /// The program's sentence, or this app's.
    Said(Phrase),
}

impl From<Phrase> for Refused {
    fn from(sentence: Phrase) -> Self {
        Self::Said(sentence)
    }
}

impl From<Unanswered> for Refused {
    fn from(unanswered: Unanswered) -> Self {
        match unanswered {
            Unanswered::Unreached(why) => {
                tracing::warn!(target: "ducktape::app", reason = "halo_unreached", error = %why.of(Tongue::English), "no node answered for the halo program");
                Self::Unreached
            }
            said => Self::Said(said.said()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ruled {
    pub attached: bool,
    pub allowed: Vec<String>,
    pub programs: Vec<Hosted>,
    pub no_account: Option<String>,
}

impl Ruled {
    pub fn shell(&self) -> bool {
        self.allowed.iter().any(|grant| grant == SHELL)
    }

    fn allowed_with_shell(&self, on: bool) -> Vec<String> {
        let mut allowed: Vec<String> = (self.allowed.iter())
            .filter(|grant| *grant != SHELL)
            .cloned()
            .collect();
        if on {
            allowed.push(SHELL.to_owned());
        }
        allowed
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Switch {
    Attach(bool),
    Shell(bool),
    Program(String, bool),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HaloState {
    pub run: Run,
    /// The halo that runs says it holds no link to its network.
    pub away: bool,
    pub key: Option<String>,
    pub ruled: Option<Result<Ruled, Refused>>,
    pub sending: bool,
    pub refused: Option<Refused>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Listen(String),
    Relaunch,
    Read,
    Start,
    Stop(HaloStop),
}

impl HaloState {
    pub fn told(&mut self, told: HaloTold, on: bool) -> Next {
        match told {
            HaloTold::Serving(HaloServing { key, http }) => {
                self.run = Run::Starting;
                self.key = Some(key);
                Next::Listen(http)
            }
            HaloTold::Reaches(reaches) => {
                self.away = !reaches;
                Next::Nothing
            }
            HaloTold::Ended(end) => {
                self.away = false;
                self.ended(end, on)
            }
        }
    }

    fn ended(&mut self, end: HaloEnd, on: bool) -> Next {
        match end {
            HaloEnd::Asked => {
                self.ruled = None;
                self.run = Run::Off;
                match on {
                    true => Next::Start,
                    false => Next::Nothing,
                }
            }
            HaloEnd::EndpointLost => {
                self.run = Run::Starting;
                Next::Relaunch
            }
            HaloEnd::Stopped(stop) => {
                self.run = Run::Stopped(stop);
                self.ruled = None;
                Next::Nothing
            }
        }
    }

    pub fn unlisted(&mut self, why: String) -> Next {
        match self.run {
            Run::Starting => Next::Stop(HaloStop::Unlisted(why)),
            _ => Next::Nothing,
        }
    }

    pub fn listed(&mut self) -> Next {
        match self.run {
            Run::Starting => {
                self.run = Run::Listed;
                Next::Read
            }
            _ => Next::Nothing,
        }
    }

    pub fn started(&mut self) {
        self.run = Run::Starting;
        self.ruled = None;
        self.refused = None;
    }

    pub fn switched(&mut self, sent: Result<(), Refused>) -> Next {
        match sent {
            Ok(()) => {
                self.refused = None;
                Next::Read
            }
            Err(why) => {
                self.sending = false;
                self.refused = Some(why);
                Next::Nothing
            }
        }
    }

    pub fn read(&mut self, ruled: Result<Ruled, Refused>, switching: bool) {
        self.ruled = Some(ruled);
        self.sending = switching;
    }

    pub fn starts(&self, on: bool, known: bool) -> bool {
        let off = self.run == Run::Off;
        on & off & known
    }

    pub fn op_of(&self, switch: &Switch) -> Option<Value> {
        let key = self.key.as_ref()?;
        let Some(Ok(ruled)) = &self.ruled else {
            return None;
        };
        let op = match switch {
            Switch::Attach(on) => json!({"attach": {"node": key, "attached": on}}),
            Switch::Shell(on) => {
                json!({"allow": {"node": key, "grants": ruled.allowed_with_shell(*on)}})
            }
            Switch::Program(program, true) => {
                json!({"place_on": {"node": key, "program": program, "folder": null}})
            }
            Switch::Program(program, false) => {
                let hosted = ruled.programs.iter().find(|it| it.program == *program)?;
                json!({"unplace": {"id": hosted.slot?.id}})
            }
        };
        Some(op)
    }
}

pub struct Halo {
    state: HaloState,
    asked: Option<HaloAsked>,
    session: Entity<Session>,
    account: Entity<Account>,
    known: Entity<Known>,
    told: mpsc::UnboundedSender<HaloTold>,
    _hearing: Task<()>,
    listen: Option<Task<()>>,
    call: Option<Task<()>>,
    reading: Option<Task<()>>,
    /// No node answered the last read: it reads again once the network is reached.
    again: Option<Task<()>>,
    /// The node whose writes of the halo program it hears, until that node refuses the feed.
    hears: Option<(String, Task<()>)>,
    ways: Ways,
    _session: Subscription,
    _account: Subscription,
    _known: Subscription,
}

type Read = rt::Fut<'static, Result<Ruled, Refused>>;

/// How it asks its node: the halo program's writes, and what its owner rules.
#[derive(Clone, Copy)]
struct Ways {
    writes: fn(&RpcClient, &str) -> crate::runtime::Writes,
    ruled: fn(Result<Seat, Phrase>, String, u64) -> Read,
}

impl Default for Ways {
    fn default() -> Self {
        Self {
            writes: crate::runtime::writes,
            ruled: |seat, key, me| Box::pin(async move { ruled_of(&seat?, &key, me).await }),
        }
    }
}

impl Halo {
    pub fn new(
        session: Entity<Session>,
        account: Entity<Account>,
        known: Entity<Known>,
        cx: &mut Context<Self>,
    ) -> Self {
        let on_session = cx.observe(&session, |this, _, cx| this.consider(cx));
        let on_account = cx.observe(&account, |this, _, cx| this.consider(cx));
        let on_known = cx.observe(&known, |this, _, cx| this.consider(cx));
        let (told, mut hearing) = mpsc::unbounded();
        let hearing = cx.spawn(async move |this, cx| {
            while let Some(told) = hearing.next().await {
                let heard = this.update(cx, |this, cx| this.heard(told, cx));
                if heard.is_err() {
                    return;
                }
            }
        });
        Self {
            state: HaloState::default(),
            asked: None,
            session,
            account,
            known,
            told,
            _hearing: hearing,
            listen: None,
            call: None,
            reading: None,
            again: None,
            hears: None,
            ways: Ways::default(),
            _session: on_session,
            _account: on_account,
            _known: on_known,
        }
    }

    pub fn get(&self) -> &HaloState {
        &self.state
    }

    pub fn here() -> bool {
        crate::contract::os().halos().is_some()
    }

    pub fn on(&self, cx: &Context<Self>) -> bool {
        let chain = &self.session.read(cx).get().chain;
        self.known.read(cx).get().halo_on(chain)
    }

    pub fn set_on(&mut self, on: bool, cx: &mut Context<Self>) {
        let chain = self.session.read(cx).get().chain.clone();
        self.known
            .update(cx, |known, cx| known.set_halo_on(&chain, on, cx));
    }

    pub fn start_again(&mut self, cx: &mut Context<Self>) {
        let Run::Stopped(_) = self.state.run else {
            return;
        };
        self.edit(|state| state.run = Run::Off, cx);
        self.consider(cx);
    }

    pub fn switch(&mut self, switch: Switch, cx: &mut Context<Self>) {
        if self.state.sending {
            return;
        }
        let Some(op) = self.state.op_of(&switch) else {
            return;
        };
        let Some((seat, ..)) = self.seated(cx) else {
            return;
        };
        self.edit(|state| state.sending = true, cx);
        let job = async move { sent(&seat?, op).await };
        self.call = Some(spawn_on_runtime(cx, job, Self::switched));
    }

    fn consider(&mut self, cx: &mut Context<Self>) {
        let Some(halos) = crate::contract::os().halos() else {
            return;
        };
        self.reads_again_if_due(cx);
        let on = self.on(cx);
        let asked = self.asked_now(cx);
        if self.state.starts(on, asked.is_some()) {
            if let Some(asked) = asked {
                self.start(asked, cx);
            }
            return;
        }
        if on {
            return;
        }
        match &self.state.run {
            Run::Off => {}
            Run::Stopped(_) => {
                self.edit(|state| state.run = Run::Off, cx);
            }
            Run::Starting | Run::Listed => {
                if let Some(asked) = &self.asked {
                    halos.stop(asked, HaloEnd::Asked);
                }
            }
        }
    }

    fn start(&mut self, asked: HaloAsked, cx: &mut Context<Self>) {
        let Some(halos) = crate::contract::os().halos() else {
            return;
        };
        halos.start(asked.clone(), self.told.clone());
        self.asked = Some(asked);
        self.listen = None;
        self.edit(HaloState::started, cx);
    }

    fn heard(&mut self, told: HaloTold, cx: &mut Context<Self>) {
        let on = self.on(cx);
        let mut next = Next::Nothing;
        self.edit(|state| next = state.told(told, on), cx);
        self.go(next, cx);
    }

    fn heard_listed(&mut self, listed: Result<Option<Vec<u8>>, String>, cx: &mut Context<Self>) {
        self.listen = None;
        let mut next = Next::Nothing;
        self.edit(
            |state| {
                next = match listed {
                    Ok(_) => state.listed(),
                    Err(why) => state.unlisted(why),
                }
            },
            cx,
        );
        self.go(next, cx);
    }

    fn go(&mut self, next: Next, cx: &mut Context<Self>) {
        match next {
            Next::Nothing => {}
            Next::Listen(http) => {
                let job = async move { (RpcClient::new(http).listed().await).map_err(said) };
                self.listen = Some(spawn_on_runtime(cx, job, Self::heard_listed));
            }
            Next::Relaunch => match self.asked_now(cx) {
                Some(asked) => self.start(asked, cx),
                None => {
                    self.edit(|state| state.run = Run::Off, cx);
                }
            },
            Next::Read => self.read(cx),
            Next::Start => self.consider(cx),
            Next::Stop(stop) => {
                let halos = crate::contract::os().halos();
                if let (Some(halos), Some(asked)) = (halos, &self.asked) {
                    halos.stop(asked, HaloEnd::Stopped(stop));
                }
            }
        }
    }

    /// Reads what its owner rules now, and hears the next write of it.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.hear_writes(cx);
        let Some((seat, key, me)) = self.seated(cx) else {
            return;
        };
        let job = (self.ways.ruled)(seat, key, me);
        self.reading = Some(spawn_on_runtime(cx, job, Self::landed));
    }

    fn hear_writes(&mut self, cx: &mut Context<Self>) {
        let client = self.account.read(cx).client();
        if self.hears_from(client.endpoint()) {
            return;
        }
        let mut writes = (self.ways.writes)(&client, HALO);
        let heard = cx.spawn(async move |this, cx| {
            while writes.next().await.is_some() {
                if this.update(cx, Self::read).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |this, _| this.hears = None);
        });
        self.hears = Some((client.endpoint().to_owned(), heard));
    }

    fn hears_from(&self, endpoint: &str) -> bool {
        (self.hears.as_ref()).is_some_and(|(node, _)| node == endpoint)
    }

    fn reads_again_if_due(&mut self, cx: &mut Context<Self>) {
        let listed = self.state.run == Run::Listed;
        let node_moved =
            self.hears.is_some() && !self.hears_from(self.account.read(cx).client().endpoint());
        let never_read = self.state.ruled.is_none() & self.reading.is_none();
        if listed & (node_moved | never_read) {
            self.read(cx);
        }
    }

    fn landed(&mut self, ruled: Result<Ruled, Refused>, cx: &mut Context<Self>) {
        self.reading = None;
        let unreached = matches!(ruled, Err(Refused::Unreached));
        self.again = unreached.then(|| self.reads_when_reached(cx));
        let switching = self.call.is_some();
        self.edit(|state| state.read(ruled, switching), cx);
    }

    fn reads_when_reached(&self, cx: &mut Context<Self>) -> Task<()> {
        let reached = self.session.read(cx).network().when_reached();
        cx.spawn(async move |this, cx| {
            if reached.await {
                let _ = this.update(cx, Self::read);
            }
        })
    }

    fn switched(&mut self, sent: Result<(), Refused>, cx: &mut Context<Self>) {
        self.call = None;
        let mut next = Next::Nothing;
        self.edit(|state| next = state.switched(sent), cx);
        self.go(next, cx);
    }

    fn asked_now(&self, cx: &Context<Self>) -> Option<HaloAsked> {
        let session = self.session.read(cx).get();
        let owner = self.me(cx)?;
        let named = !session.network.is_empty();
        let reached = !session.connected_rpc.is_empty();
        (named & reached).then(|| HaloAsked {
            network: session.network.clone(),
            founded: session.founded,
            join: session.connected_rpc.clone(),
            owner,
        })
    }

    fn me(&self, cx: &Context<Self>) -> Option<u64> {
        match self.account.read(cx).get().account {
            Some(Some((number, _))) => Some(number),
            _ => None,
        }
    }

    fn seated(&self, cx: &Context<Self>) -> Option<(Result<Seat, Phrase>, String, u64)> {
        let key = self.state.key.clone()?;
        let me = self.me(cx)?;
        let account = self.account.read(cx);
        let seat = Seat::new(account.client(), account.seat());
        Some((seat, key, me))
    }

    fn edit(&mut self, edit: impl FnOnce(&mut HaloState), cx: &mut Context<Self>) -> bool {
        super::slice::edit_compared(&mut self.state, edit, cx)
    }
}

impl Drop for Halo {
    fn drop(&mut self) {
        let Some(halos) = crate::contract::os().halos() else {
            return;
        };
        if let Some(asked) = &self.asked {
            halos.leave(asked, &self.told);
        }
    }
}

fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

async fn asked(seat: &Seat, query: Value) -> Result<Value, Refused> {
    Ok(seat.node().host.ask(HALO, query).await?)
}

async fn sent(seat: &Seat, op: Value) -> Result<(), Refused> {
    seat.node().host.send(HALO, op).await?;
    Ok(())
}

async fn ruled_of(seat: &Seat, key: &str, me: u64) -> Result<Ruled, Refused> {
    let listed = asked(seat, json!({"node": {"key": key}})).await?;
    match claim_of(&listed["node"], me) {
        Claim::Owned => {}
        Claim::Asked => sent(seat, json!({"claim": {"node": key}})).await?,
        Claim::Other => {
            return Err(Refused::Said(phrase(
                "The chain lists this halo for another account.",
                "체인에는 이 halo가 다른 계정의 것으로 올라 있습니다.",
            )));
        }
    }
    let hosting = asked(seat, json!({"hosting": {"key": key}})).await?;
    let mut placements = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"placements": {"node": key, "after": after, "limit": PAGE}});
        let reply = asked(seat, page).await?;
        let read = &reply["placements"];
        placements.extend(read["placements"].as_array().cloned().unwrap_or_default());
        after = read["next"].clone();
        if after.is_null() {
            break;
        }
    }
    let mut granted = Vec::new();
    let mut after = Value::Null;
    loop {
        let reply = asked(seat, json!({"grants_of": {"after": after, "limit": PAGE}})).await?;
        let read = &reply["grants_of"];
        granted.extend(read["grants"].as_array().cloned().unwrap_or_default());
        after = read["next"].clone();
        if after.is_null() {
            break;
        }
    }
    let writes = asked(seat, json!({"writes": {"key": key}})).await;
    Ok(Ruled {
        no_account: writes.ok().and_then(|reply| no_account(&reply["writes"])),
        ..ruled_from(&hosting["hosting"], &placements, &granted, me)
    })
}

fn no_account(writes: &Value) -> Option<String> {
    writes["why"].as_str().map(str::to_owned)
}

#[derive(Debug, PartialEq, Eq)]
enum Claim {
    Owned,
    Asked,
    Other,
}

fn claim_of(node: &Value, me: u64) -> Claim {
    if node["owner"].as_u64() == Some(me) {
        return Claim::Owned;
    }
    match node["asks"].as_u64() == Some(me) {
        true => Claim::Asked,
        false => Claim::Other,
    }
}

fn words(listed: &Value) -> Vec<String> {
    let listed = listed.as_array().cloned().unwrap_or_default();
    (listed.iter())
        .filter_map(|word| word.as_str().map(str::to_owned))
        .collect()
}

fn ruled_from(hosting: &Value, placements: &[Value], granted: &[Value], me: u64) -> Ruled {
    let slot_of = |program: &str| {
        let placed = placements.iter().find(|it| it["program"] == program)?;
        Some(Slot {
            id: placed["id"].as_u64()?,
            by_owner: placed["by"].as_u64() == Some(me),
        })
    };
    let programs = (granted.iter())
        .filter_map(|row| row["program"].as_str())
        .map(|program| Hosted {
            program: program.to_owned(),
            slot: slot_of(program),
        })
        .collect();
    Ruled {
        attached: hosting["chain_places"].as_bool().unwrap_or(false),
        allowed: words(&hosting["allowed"]),
        programs,
        no_account: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::cell::RefCell;
    use std::collections::VecDeque;

    thread_local! {
        static WRITES: RefCell<Vec<tokio::sync::mpsc::Sender<()>>> =
            const { RefCell::new(Vec::new()) };
        static RULED: RefCell<VecDeque<Result<Ruled, Refused>>> =
            const { RefCell::new(VecDeque::new()) };
    }

    fn played() -> Ways {
        Ways {
            writes: |_, program| {
                assert_eq!(program, HALO);
                let (tell, writes) = crate::runtime::Writes::idle();
                WRITES.with(|kept| kept.borrow_mut().push(tell));
                writes
            },
            ruled: |_, _, _| {
                let ruled = RULED.with(|ruled| ruled.borrow_mut().pop_front());
                Box::pin(std::future::ready(ruled.expect("a read nothing asked for")))
            },
        }
    }

    fn answers(ruled: impl IntoIterator<Item = Result<Ruled, Refused>>) {
        RULED.with(|kept| kept.borrow_mut().extend(ruled));
    }

    fn written(feed: usize) {
        WRITES.with(|kept| kept.borrow()[feed].try_send(()).expect("it hears the node"));
    }

    fn attached(attached: bool) -> Ruled {
        Ruled {
            attached,
            ..Ruled::default()
        }
    }

    fn listed(cx: &mut TestAppContext) -> (Entity<Halo>, Entity<Account>) {
        WRITES.with(|kept| kept.borrow_mut().clear());
        RULED.with(|kept| kept.borrow_mut().clear());
        cx.update(|cx| {
            let session = super::super::tests::session(cx);
            let (_, account, _) = session.read(cx).parts();
            let me = super::super::AccountState {
                account: Some(Some((7, "eddy".to_owned()))),
                ..Default::default()
            };
            account.update(cx, |account, cx| {
                account.seed_network("http://127.0.0.1:1", "halo-net", "ed25519:7");
                account.seed(me, None, None, cx);
            });
            let known = cx.new(Known::load);
            let halo = cx.new(|cx| {
                let mut halo = Halo::new(session, account.clone(), known, cx);
                halo.ways = played();
                halo.state.run = Run::Listed;
                halo.state.key = Some("0c6f".to_owned());
                halo
            });
            (halo, account)
        })
    }

    fn ruled(halo: &Entity<Halo>, cx: &TestAppContext) -> Option<Result<Ruled, Refused>> {
        halo.read_with(cx, |halo, _| halo.get().ruled.clone())
    }

    #[gpui_kit::test]
    fn rules_that_could_not_be_read_are_read_at_the_next_write_of_them(cx: &mut TestAppContext) {
        let (halo, _) = listed(cx);
        answers([Err(Refused::Unreached)]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Err(Refused::Unreached)));
        answers([Ok(attached(true))]);
        written(0);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(true))));
        answers([Ok(attached(false))]);
        written(0);
        cx.run_until_parked();
        assert_eq!(
            ruled(&halo, cx),
            Some(Ok(attached(false))),
            "another device's"
        );
    }

    #[gpui_kit::test]
    fn rules_no_node_answered_for_come_by_themselves_once_the_network_is_reached(
        cx: &mut TestAppContext,
    ) {
        let (halo, _) = listed(cx);
        let network = halo.read_with(cx, |halo, cx| halo.session.read(cx).network().clone());
        answers([Err(Refused::Unreached)]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Err(Refused::Unreached)));
        answers([Err(Refused::Unreached)]);
        network.head_reached(7);
        cx.run_until_parked();
        answers([Ok(attached(true))]);
        network.head_reached(8);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(true))));
        network.head_reached(9);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn rules_are_read_again_off_the_node_the_app_moved_to(cx: &mut TestAppContext) {
        let (halo, account) = listed(cx);
        answers([Ok(attached(true))]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        answers([Ok(attached(false))]);
        account.update(cx, |account, _| {
            account.seed_network("http://127.0.0.1:2", "halo-net", "ed25519:7")
        });
        halo.update(cx, Halo::reads_again_if_due);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(false))));
        answers([Ok(attached(true))]);
        written(1);
        cx.run_until_parked();
        assert_eq!(
            ruled(&halo, cx),
            Some(Ok(attached(true))),
            "it hears that node"
        );
    }

    #[gpui_kit::test]
    fn a_write_heard_while_a_switch_is_on_its_way_leaves_the_switch_on_its_way(
        cx: &mut TestAppContext,
    ) {
        let (halo, _) = listed(cx);
        answers([Ok(attached(false))]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        halo.update(cx, |halo, _| {
            halo.state.sending = true;
            halo.call = Some(Task::ready(()));
        });
        answers([Ok(attached(true))]);
        written(0);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(true))));
        let sending = halo.read_with(cx, |halo, _| halo.get().sending);
        assert!(
            sending,
            "its own write ended the switch before it was answered"
        );
        answers([Ok(attached(true))]);
        halo.update(cx, |halo, cx| halo.switched(Ok(()), cx));
        cx.run_until_parked();
        assert!(!halo.read_with(cx, |halo, _| halo.get().sending));
    }

    fn listed_with(ruled: Ruled) -> HaloState {
        HaloState {
            run: Run::Listed,
            away: false,
            key: Some("0c6f".to_owned()),
            ruled: Some(Ok(ruled)),
            sending: false,
            refused: None,
        }
    }

    fn serving() -> HaloTold {
        HaloTold::Serving(HaloServing {
            key: "0c6f".to_owned(),
            http: "http://127.0.0.1:4000".to_owned(),
        })
    }

    #[test]
    fn a_lost_endpoint_relaunches_and_every_other_end_stops_or_turns_off() {
        let mut state = HaloState::default();
        state.started();
        let listen = Next::Listen("http://127.0.0.1:4000".to_owned());
        assert_eq!(state.told(serving(), true), listen);
        assert_eq!(state.run, Run::Starting);
        assert_eq!(state.key.as_deref(), Some("0c6f"));
        assert_eq!(state.listed(), Next::Read);
        assert_eq!(state.run, Run::Listed);
        assert_eq!(state.listed(), Next::Nothing);
        assert_eq!(
            state.told(HaloTold::Ended(HaloEnd::EndpointLost), true),
            Next::Relaunch
        );
        assert_eq!(state.run, Run::Starting);
        let failed = HaloStop::Failed("no owner".to_owned());
        let told = HaloTold::Ended(HaloEnd::Stopped(failed.clone()));
        assert_eq!(state.told(told, true), Next::Nothing);
        assert_eq!(state.run, Run::Stopped(failed));
        assert_eq!(state.listed(), Next::Nothing);
        let asked = HaloTold::Ended(HaloEnd::Asked);
        assert_eq!(state.told(asked.clone(), false), Next::Nothing);
        assert_eq!(state.run, Run::Off);
        assert_eq!(state.told(asked, true), Next::Start);
        assert_eq!(state.run, Run::Off);
    }

    #[test]
    fn a_halo_away_from_its_network_runs_on_until_it_reaches_it_or_ends() {
        let mut state = HaloState::default();
        state.started();
        state.told(serving(), true);
        let away = HaloTold::Reaches(false);
        assert_eq!(state.told(away.clone(), true), Next::Nothing);
        assert_eq!((&state.run, state.away), (&Run::Starting, true));
        assert_eq!(state.told(HaloTold::Reaches(true), true), Next::Nothing);
        assert_eq!(state.listed(), Next::Read);
        assert_eq!((&state.run, state.away), (&Run::Listed, false));
        assert_eq!(state.told(away.clone(), true), Next::Nothing);
        assert_eq!((&state.run, state.away), (&Run::Listed, true));
        for end in [
            HaloEnd::Asked,
            HaloEnd::EndpointLost,
            HaloEnd::Stopped(HaloStop::Ended),
        ] {
            state.told(away.clone(), true);
            state.told(HaloTold::Ended(end), true);
            assert!(!state.away, "a halo that ended is away from nothing");
        }
    }

    #[test]
    fn a_halo_that_never_lists_is_stopped_and_then_says_why() {
        let mut state = HaloState::default();
        state.started();
        let listen = Next::Listen("http://127.0.0.1:4000".to_owned());
        assert_eq!(state.told(serving(), true), listen);
        let unlisted = HaloStop::Unlisted("503: not listed".to_owned());
        let stop = Next::Stop(unlisted.clone());
        assert_eq!(state.unlisted("503: not listed".to_owned()), stop);
        assert_eq!(state.run, Run::Starting);
        let ended = HaloTold::Ended(HaloEnd::Stopped(unlisted.clone()));
        assert_eq!(state.told(ended, true), Next::Nothing);
        assert_eq!(state.run, Run::Stopped(unlisted));
        state.run = Run::Listed;
        assert_eq!(state.unlisted("late".to_owned()), Next::Nothing);
    }

    #[test]
    fn it_starts_only_switched_on_from_off_with_its_network_and_owner_known() {
        let mut state = HaloState::default();
        assert!(state.starts(true, true));
        assert!(!state.starts(false, true));
        assert!(!state.starts(true, false));
        state.run = Run::Stopped(HaloStop::Ended);
        assert!(!state.starts(true, true));
        state.run = Run::Listed;
        assert!(!state.starts(true, true));
    }

    #[test]
    fn a_node_is_claimed_only_when_its_register_asks_this_account() {
        assert_eq!(
            claim_of(&json!({"owner": 21, "asks": null}), 21),
            Claim::Owned
        );
        assert_eq!(
            claim_of(&json!({"owner": null, "asks": 21}), 21),
            Claim::Asked
        );
        assert_eq!(
            claim_of(&json!({"owner": 148, "asks": 21}), 21),
            Claim::Asked
        );
        assert_eq!(
            claim_of(&json!({"owner": 148, "asks": null}), 21),
            Claim::Other
        );
    }

    #[test]
    fn each_program_with_a_grants_row_is_a_row_marked_by_who_placed_its_slot() {
        let hosting = json!({"chain_places": true, "allowed": ["process", "shell"]});
        let placements = [
            json!({"id": 4, "program": "compute", "by": 21}),
            json!({"id": 9, "program": "model", "by": 17}),
        ];
        let row =
            |program| json!({"program": program, "grants": {"grants": ["submit"], "targets": []}});
        let granted = [row("compute"), row("model"), row("rank")];
        let ruled = ruled_from(&hosting, &placements, &granted, 21);
        assert!(ruled.attached);
        assert!(ruled.shell());
        let slot = |id, by_owner| Some(Slot { id, by_owner });
        let rows: Vec<(&str, Option<Slot>)> = (ruled.programs.iter())
            .map(|it| (it.program.as_str(), it.slot))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("compute", slot(4, true)),
                ("model", slot(9, false)),
                ("rank", None)
            ]
        );
    }

    #[test]
    fn a_node_that_got_no_account_says_why_and_one_that_writes_says_nothing() {
        let why = "this key only reads as account 15";
        let without = json!({"account": null, "why": why});
        assert_eq!(no_account(&without).as_deref(), Some(why));
        assert_eq!(no_account(&json!({"account": 40, "why": null})), None);
        assert_eq!(no_account(&Value::Null), None);
    }

    #[test]
    fn each_switch_sends_the_owners_op_over_what_the_chain_last_answered() {
        let ruled = Ruled {
            attached: false,
            allowed: vec!["process".to_owned(), "shell".to_owned()],
            programs: vec![Hosted {
                program: "compute".to_owned(),
                slot: Some(Slot {
                    id: 4,
                    by_owner: true,
                }),
            }],
            no_account: None,
        };
        let state = listed_with(ruled);
        let attach = state.op_of(&Switch::Attach(true));
        assert_eq!(
            attach,
            Some(json!({"attach": {"node": "0c6f", "attached": true}}))
        );
        let shell = state.op_of(&Switch::Shell(false));
        assert_eq!(
            shell,
            Some(json!({"allow": {"node": "0c6f", "grants": ["process"]}}))
        );
        let place = state.op_of(&Switch::Program("rank".to_owned(), true));
        let placed = json!({"place_on": {"node": "0c6f", "program": "rank", "folder": null}});
        assert_eq!(place, Some(placed));
        let unplace = state.op_of(&Switch::Program("compute".to_owned(), false));
        assert_eq!(unplace, Some(json!({"unplace": {"id": 4}})));
        assert_eq!(
            state.op_of(&Switch::Program("rank".to_owned(), false)),
            None
        );
        assert_eq!(HaloState::default().op_of(&Switch::Attach(true)), None);
    }

    #[test]
    fn a_node_that_did_not_answer_leaves_its_words_to_the_log() {
        let cut = Unanswered::Unreached(Phrase::as_is("tcp connect error"));
        assert_eq!(Refused::from(cut), Refused::Unreached);
        let refusal = Unanswered::Refused(abi::Refusal::new("not_owner", "not the owner"));
        let said = Refused::Said(refusal.clone().said());
        assert_eq!(Refused::from(refusal), said);
    }

    #[test]
    fn a_refused_switch_keeps_what_the_chain_last_answered_and_says_why() {
        let ruled = Ruled {
            attached: true,
            ..Ruled::default()
        };
        let mut state = listed_with(ruled.clone());
        state.sending = true;
        let not_the_owner = Refused::Said(Phrase::as_is("not the owner"));
        let refused = state.switched(Err(not_the_owner.clone()));
        assert_eq!(refused, Next::Nothing);
        assert!(!state.sending);
        assert_eq!(state.ruled, Some(Ok(ruled)));
        assert_eq!(state.refused, Some(not_the_owner));
        state.sending = true;
        assert_eq!(state.switched(Ok(())), Next::Read);
        assert!(state.sending, "until what it changed is read");
        state.read(Ok(Ruled::default()), false);
        assert!(!state.sending);
        assert_eq!(state.ruled, Some(Ok(Ruled::default())));
        assert_eq!(state.refused, None);
    }
}
