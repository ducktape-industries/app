//! This computer's halo on one network: the run the shell keeps for it, as its steps tell it, with
//! the newest lines halos wrote to the app's log, and what its owner rules for it on chain, read
//! back after each switch the owner's op sends.

use std::collections::VecDeque;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::{Context, Entity, Subscription, Task};
use serde_json::{Value, json};

use super::{Account, Prefs, Session, Slice, spawn_on_runtime};
use crate::backend::RpcClient;
use crate::backend::founding::Seat;
use crate::contract::{HaloAsked, HaloEnd, HaloStop, HaloTold};

const HALO: &str = "halo";
const SHELL: &str = "shell";
const PAGE: u64 = 100;
pub const SAID_LINES: usize = 20;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ruled {
    pub attached: bool,
    pub allowed: Vec<String>,
    pub programs: Vec<Hosted>,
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
    pub key: Option<String>,
    pub ruled: Option<Result<Ruled, String>>,
    pub sending: bool,
    pub refused: Option<String>,
    pub said: VecDeque<String>,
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
            HaloTold::Said(line) => {
                if self.said.len() == SAID_LINES {
                    self.said.pop_front();
                }
                self.said.push_back(line);
                Next::Nothing
            }
            HaloTold::Serving { key, http } => {
                self.run = Run::Starting;
                self.key = Some(key);
                Next::Listen(http)
            }
            HaloTold::Ended(HaloEnd::Asked) => {
                self.ruled = None;
                self.run = Run::Off;
                match on {
                    true => Next::Start,
                    false => Next::Nothing,
                }
            }
            HaloTold::Ended(HaloEnd::EndpointLost) => {
                self.run = Run::Starting;
                Next::Relaunch
            }
            HaloTold::Ended(HaloEnd::Stopped(stop)) => {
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

    pub fn switched(&mut self, ruled: Result<Ruled, String>) {
        self.sending = false;
        match ruled {
            Ok(ruled) => {
                self.ruled = Some(Ok(ruled));
                self.refused = None;
            }
            Err(why) => self.refused = Some(why),
        }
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
    prefs: Entity<Slice<Prefs>>,
    told: mpsc::UnboundedSender<HaloTold>,
    _hearing: Task<()>,
    listen: Option<Task<()>>,
    call: Option<Task<()>>,
    _session: Subscription,
    _account: Subscription,
    _prefs: Subscription,
}

impl Halo {
    pub fn new(
        session: Entity<Session>,
        account: Entity<Account>,
        prefs: Entity<Slice<Prefs>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let on_session = cx.observe(&session, |this, _, cx| this.consider(cx));
        let on_account = cx.observe(&account, |this, _, cx| this.consider(cx));
        let on_prefs = cx.observe(&prefs, |this, _, cx| this.consider(cx));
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
            prefs,
            told,
            _hearing: hearing,
            listen: None,
            call: None,
            _session: on_session,
            _account: on_account,
            _prefs: on_prefs,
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
        self.prefs.read(cx).get().halo_on(chain)
    }

    pub fn set_on(&mut self, on: bool, cx: &mut Context<Self>) {
        let chain = self.session.read(cx).get().chain.clone();
        self.prefs
            .update(cx, |prefs, cx| prefs.set_halo_on(&chain, on, cx));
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
        let Some((seat, key, me)) = self.seated(cx) else {
            return;
        };
        self.edit(|state| state.sending = true, cx);
        let job = async move {
            let seat = seat?;
            sent(&seat, op).await?;
            ruled_of(&seat, &key, me).await
        };
        self.call = Some(spawn_on_runtime(cx, job, Self::switched));
    }

    fn consider(&mut self, cx: &mut Context<Self>) {
        let Some(halos) = crate::contract::os().halos() else {
            return;
        };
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

    fn heard_listed(&mut self, listed: Result<(), String>, cx: &mut Context<Self>) {
        self.listen = None;
        let mut next = Next::Nothing;
        self.edit(
            |state| {
                next = match listed {
                    Ok(()) => state.listed(),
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

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some((seat, key, me)) = self.seated(cx) else {
            return;
        };
        let job = async move { ruled_of(&seat?, &key, me).await };
        self.call = Some(spawn_on_runtime(cx, job, Self::landed));
    }

    fn landed(&mut self, ruled: Result<Ruled, String>, cx: &mut Context<Self>) {
        self.call = None;
        self.edit(|state| state.ruled = Some(ruled), cx);
    }

    fn switched(&mut self, ruled: Result<Ruled, String>, cx: &mut Context<Self>) {
        self.call = None;
        self.edit(|state| state.switched(ruled), cx);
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

    fn seated(&self, cx: &Context<Self>) -> Option<(Result<Seat, String>, String, u64)> {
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

async fn asked(seat: &Seat, query: Value) -> Result<Value, String> {
    let node = seat.node();
    (node.host.ask(HALO, query).await).map_err(|refusal| refusal.sentence)
}

async fn sent(seat: &Seat, op: Value) -> Result<(), String> {
    let node = seat.node();
    (node.host.send(HALO, op).await)
        .map(drop)
        .map_err(|refusal| refusal.sentence)
}

async fn ruled_of(seat: &Seat, key: &str, me: u64) -> Result<Ruled, String> {
    let listed = asked(seat, json!({"node": {"key": key}})).await?;
    match claim_of(&listed["node"], me) {
        Claim::Owned => {}
        Claim::Asked => sent(seat, json!({"claim": {"node": key}})).await?,
        Claim::Other => {
            return Err("The chain lists this halo for another account.".to_owned());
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
    Ok(ruled_from(&hosting["hosting"], &placements, &granted, me))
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed_with(ruled: Ruled) -> HaloState {
        HaloState {
            run: Run::Listed,
            key: Some("0c6f".to_owned()),
            ruled: Some(Ok(ruled)),
            sending: false,
            refused: None,
            said: VecDeque::new(),
        }
    }

    fn serving() -> HaloTold {
        HaloTold::Serving {
            key: "0c6f".to_owned(),
            http: "http://127.0.0.1:4000".to_owned(),
        }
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
    fn the_newest_lines_said_are_kept_through_a_stop_and_the_oldest_go_past_the_bound() {
        let mut state = HaloState::default();
        state.started();
        for n in 0..SAID_LINES + 2 {
            assert_eq!(
                state.told(HaloTold::Said(format!("line {n}")), true),
                Next::Nothing
            );
        }
        assert_eq!(state.run, Run::Starting);
        let stop = HaloTold::Ended(HaloEnd::Stopped(HaloStop::Crashed("boom".to_owned())));
        assert_eq!(state.told(stop, true), Next::Nothing);
        assert_eq!(state.said.len(), SAID_LINES);
        assert_eq!(state.said.front().map(String::as_str), Some("line 2"));
        let newest = format!("line {}", SAID_LINES + 1);
        assert_eq!(state.said.back(), Some(&newest));
        state.started();
        assert_eq!(state.said.len(), SAID_LINES);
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
    fn a_refused_switch_keeps_what_the_chain_last_answered_and_says_why() {
        let ruled = Ruled {
            attached: true,
            ..Ruled::default()
        };
        let mut state = listed_with(ruled.clone());
        state.sending = true;
        state.switched(Err("not the owner".to_owned()));
        assert!(!state.sending);
        assert_eq!(state.ruled, Some(Ok(ruled)));
        assert_eq!(state.refused.as_deref(), Some("not the owner"));
        state.sending = true;
        state.switched(Ok(Ruled::default()));
        assert_eq!(state.ruled, Some(Ok(Ruled::default())));
        assert_eq!(state.refused, None);
    }
}
