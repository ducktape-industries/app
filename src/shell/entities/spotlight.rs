//! ⌘K, one for the whole app: what is typed, the picked row, and what the text finds, held apart by
//! who found it, each network and then the app itself: in which order it is listed is for the view
//! that lays it out to say (`spotlight_view.rs`). In Ask, where the typed text sent to an agent as
//! a new quickchat stands.
use super::overlays::ActSpot;
use super::{Picked, RowNetwork, Slice, Spot, SpotRow};
use crate::backend::SpotlightRecent;
use crate::runtime::acts::Offered;
use crate::runtime::{RailRow, Ships};
use crate::ui::layout::{Layout, Side};
use ::words::Fit;
use ducktape_host::backend::quickchat::AskableAgent;
use ducktape_host::backend::quickchat::Asked;
use ducktape_host::backend::search::{Bodies, Found as Body};
use ducktape_host::locale::{Both, Phrase, Tongue, Words};
use ducktape_host::session::NetworkAction;
use gpui_kit::{Context, Task};
use view_wire::methods::Findable;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpotlightState {
    pub(crate) query: String,
    /// The row of the list picked, by its number; none for the first.
    pub(crate) pick: Option<u64>,
    pub(crate) mode: Mode,
    pub(crate) menu: Option<usize>,
    pub(crate) asking: Asking,
    pub(crate) ask_picked: Option<(String, u64)>,
    pub(crate) searched: Searched,
    pub(crate) filling: Option<Picked>,
}

/// What Spotlight's one field does: find a row to run, or ask an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Find a row to run.
    #[default]
    Search,
    /// Send the text to an agent as a new quickchat.
    Ask,
}

/// Where an ask of the text in the field stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Asking {
    /// Nothing sent for this text.
    #[default]
    Typing,
    /// Sent under `message_id`, its answer not back yet.
    Sending { message_id: String },
    /// Refused or never sent: nothing opened, the text stays.
    Refused(Phrase),
    /// Sent and its answer went missing: sending again reuses its message id.
    Unknown { message_id: String, said: Phrase },
}

/// The text message and page bodies were searched for last, and each network's search of it by
/// chain.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Searched {
    pub(crate) text: String,
    networks: Vec<(String, Search)>,
}

/// One network's search of bodies. What it answered last stands until it answers the text typed, so
/// no row goes and comes back with each letter.
#[derive(Clone, Debug, PartialEq)]
struct Search {
    answered: Option<Bodies>,
    is_out: bool,
}

/// What Spotlight holds, and the searches of bodies its text has out: one let go stops there.
pub(crate) struct Spotlight {
    state: Slice<SpotlightState>,
    searches: Vec<Task<()>>,
}

impl Default for Spotlight {
    fn default() -> Self {
        Self {
            state: Slice::new(SpotlightState::default()),
            searches: Vec::new(),
        }
    }
}

impl std::ops::Deref for Spotlight {
    type Target = Slice<SpotlightState>;

    fn deref(&self) -> &Slice<SpotlightState> {
        &self.state
    }
}

impl std::ops::DerefMut for Spotlight {
    fn deref_mut(&mut self) -> &mut Slice<SpotlightState> {
        &mut self.state
    }
}

impl Spotlight {
    pub(crate) fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        let _timed = crate::perf::time(crate::perf::Key::Shell, "reducer.overlay");
        self.edit(|spotlight| spotlight.typed(query), cx);
    }

    pub(crate) fn opened(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.open_in(mode), cx);
    }

    pub(crate) fn fill(&mut self, picked: Picked, cx: &mut Context<Self>) {
        self.edit(
            |spotlight| {
                spotlight.typed(String::new());
                spotlight.filling = Some(picked);
            },
            cx,
        );
    }

    pub(crate) fn filled(&mut self, cx: &mut Context<Self>) -> Option<Picked> {
        let mut ran = None;
        self.edit(|spotlight| ran = spotlight.take_value(), cx);
        ran
    }

    pub(crate) fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.turned_to(mode), cx);
    }

    pub(crate) fn show_menu(&mut self, at: usize, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.menu = Some(at), cx);
    }

    pub(crate) fn hide_menu(&mut self, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.menu = None, cx);
    }

    pub(crate) fn move_menu(&mut self, down: bool, rows: usize, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.menu_moved(down, rows), cx);
    }

    pub(crate) fn chose_agent(&mut self, chain: String, agent: u64, cx: &mut Context<Self>) {
        self.edit(
            |spotlight| {
                spotlight.ask_picked = Some((chain, agent));
                spotlight.menu = None;
            },
            cx,
        );
    }

    pub(crate) fn sending(&mut self, message_id: String, cx: &mut Context<Self>) {
        self.edit(
            |spotlight| spotlight.asking = Asking::Sending { message_id },
            cx,
        );
    }

    pub(crate) fn landed(&mut self, message_id: &str, asked: &Asked, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.land(message_id, asked), cx);
    }

    pub(crate) fn searching(
        &mut self,
        text: String,
        searches: Vec<(String, Task<()>)>,
        cx: &mut Context<Self>,
    ) {
        let (chains, searches) = searches.into_iter().unzip();
        self.searches = searches;
        self.edit(|spotlight| spotlight.search(text, chains), cx);
    }

    pub(crate) fn stop_searching(&mut self, cx: &mut Context<Self>) {
        self.searches.clear();
        self.edit(SpotlightState::stopped, cx);
    }

    #[cfg(test)]
    pub(crate) fn searches(&self) -> usize {
        self.searches.len()
    }

    pub(crate) fn searched(
        &mut self,
        text: &str,
        chain: &str,
        bodies: Bodies,
        cx: &mut Context<Self>,
    ) {
        self.edit(|spotlight| spotlight.land_bodies(text, chain, bodies), cx);
    }

    pub(crate) fn pick(&mut self, row: Option<u64>, cx: &mut Context<Self>) {
        let _timed = crate::perf::time(crate::perf::Key::Shell, "reducer.overlay");
        self.edit(|spotlight| spotlight.pick = row, cx);
    }
}

const PROGRAM: Both<&str> = Both::new("Program", "프로그램");
const NETWORK: Both<&str> = Both::new("Network", "네트워크");
const COMMAND: Both<&str> = Both::new("Command", "명령");
const NOT_CONNECTED: Both<&str> = Both::new("not connected", "연결 안 됨");
const MESSAGES: Both<&str> = Both::new("Messages", "메시지");
const PAGES: Both<&str> = Both::new("Pages", "페이지");
const MESSAGE: Both<&str> = Both::new("Message", "메시지");
const PAGE: Both<&str> = Both::new("Page", "페이지");

/// A network Spotlight lists, in the order Settings › Networks lists them: its name, the node a
/// pick of it reaches, and what it offers once the app holds it connected.
pub(crate) struct SpotNetwork<'a> {
    pub(crate) label: String,
    pub(crate) host: String,
    pub(crate) node: String,
    pub(crate) reached: Option<Reached<'a>>,
}

/// A network the app holds: its chain, whether its node answers now, its rail, what its views offer
/// Search, what its account can do, and the programs its own windows hold.
pub(crate) struct Reached<'a> {
    pub(crate) chain: String,
    pub(crate) connected: bool,
    pub(crate) rail: &'a [RailRow],
    pub(crate) findable: Vec<Findable>,
    pub(crate) acts: Vec<Offered>,
    pub(crate) keyed: bool,
    pub(crate) without_an_account: bool,
    pub(crate) held: Vec<&'static str>,
}

/// The networks the app holds, as Spotlight's rows name them.
pub(crate) fn row_networks(networks: &[SpotNetwork<'_>]) -> Vec<RowNetwork> {
    (networks.iter())
        .filter_map(|network| {
            let reached = network.reached.as_ref()?;
            Some(RowNetwork {
                chain: reached.chain.clone(),
                label: network.label.clone(),
                connected: reached.connected,
            })
        })
        .collect()
}

fn owner_of(rail: &[RailRow], link: &str) -> String {
    let Ok(link) = ducklink::Link::parse(link) else {
        return String::new();
    };
    (rail.iter())
        .find(|listed| listed.program == link.program)
        .map_or(link.program, |listed| listed.label.clone())
}

/// What Search offers to do with a desk that shows something: its window with the keys to a side, or shown
/// alone where the desk is split.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arranges {
    alone: Option<bool>,
}

impl Arranges {
    pub(crate) fn of(layout: &Layout) -> Option<Self> {
        layout.front().map(|_| Self {
            alone: layout.stands_alone(),
        })
    }
}

/// The rows on offer, those of each network the app holds apart from the app's own.
pub(crate) struct OnOffer {
    networks: Vec<(RowNetwork, Vec<SpotRow>)>,
    own: Vec<SpotRow>,
}

impl OnOffer {
    /// Every row, the networks' before the app's own.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(crate) fn rows(self) -> impl Iterator<Item = SpotRow> {
        let theirs = self.networks.into_iter().flat_map(|(_, rows)| rows);
        theirs.chain(self.own)
    }
}

/// What the text finds, by who found it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    /// What was typed, without the spaces around it.
    pub(crate) text: String,
    pub(crate) sources: Vec<Source>,
}

/// What one of them found: a network, or the app itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    /// It is the network of the window in front.
    pub(crate) in_front: bool,
    /// It searches its messages and pages, and has answered nothing yet that could stand here.
    pub(crate) searching: bool,
    /// It searches them for the text typed, and the ones here are what an earlier text found.
    pub(crate) earlier: bool,
    /// Some of its messages or pages could not be searched.
    pub(crate) missed: bool,
    pub(crate) sections: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub(crate) title: Option<Both<&'static str>>,
    pub(crate) rows: Vec<SpotRow>,
}

pub(crate) fn listed(
    networks: &[SpotNetwork<'_>],
    t: Tongue,
    headless: bool,
    desk: Option<Arranges>,
    on_top: Option<(crate::shell::WindowKey, bool)>,
) -> OnOffer {
    let row = |kind: Phrase, title: Words, meta: Words, spot, network| SpotRow {
        kind,
        title,
        meta,
        spot,
        held: false,
        network,
    };
    let held = networks
        .iter()
        .filter_map(|network| network.reached.as_ref());
    let reached: Vec<(RowNetwork, &Reached<'_>)> =
        row_networks(networks).into_iter().zip(held).collect();
    let mut offered = Vec::with_capacity(reached.len());
    for (named, reached) in &reached {
        let mut rows = Vec::new();
        let views = reached
            .rail
            .iter()
            .filter(|listed| listed.ships == Ships::View)
            .filter(|listed| listed.door != crate::runtime::Door::LinksOnly);
        rows.extend(views.map(|listed| SpotRow {
            kind: PROGRAM.into(),
            title: Words::as_is(listed.label.clone()),
            meta: Words::as_is(listed.group.clone().unwrap_or_default()),
            spot: Spot::Open(listed.program),
            held: reached.held.contains(&listed.program),
            network: Some(named.clone()),
        }));
        rows.extend(reached.findable.iter().cloned().map(|item| {
            let owner = owner_of(reached.rail, &item.link);
            let spot = Spot::Link(item.link);
            row(
                Phrase::as_is(owner),
                Words::as_is(item.title),
                Words::default(),
                spot,
                Some(named.clone()),
            )
        }));
        rows.extend(reached.acts.iter().cloned().map(|offered| {
            let owner = (reached.rail.iter())
                .find(|listed| listed.program == offered.program)
                .map_or_else(|| offered.program.to_owned(), |listed| listed.label.clone());
            let act = offered.offer;
            let title = format!("{} · {}", act.name, act.target);
            let inputs = (act.inputs.into_iter())
                .map(|input| (input.name, input.about))
                .collect();
            let spot = Spot::Act(ActSpot {
                chain: offered.chain,
                instance: offered.instance,
                key: act.key,
                title: title.clone(),
                inputs,
                values: Vec::new(),
            });
            row(
                Phrase::as_is(owner),
                Words::as_is(title),
                Words::as_is(act.place),
                spot,
                Some(named.clone()),
            )
        }));
        offered.push((named.clone(), rows));
    }
    let mut rows = Vec::new();
    for network in networks {
        let meta = match network.reached {
            Some(_) => Words::as_is(network.host.clone()),
            None => NOT_CONNECTED.said(t),
        };
        let spot = Spot::Network(NetworkAction::Switch(network.node.clone()));
        rows.push(row(
            NETWORK.into(),
            Words::as_is(network.label.clone()),
            meta,
            spot,
            None,
        ));
    }
    rows.push(row(
        COMMAND.into(),
        t.says("Help", "도움말"),
        t.says("keys and the desk", "키와 데스크"),
        Spot::Help,
        None,
    ));
    rows.push(row(
        COMMAND.into(),
        t.says("Ducktape settings", "Ducktape 설정"),
        t.says("theme, networks", "테마, 네트워크"),
        Spot::Settings,
        None,
    ));
    if headless {
        rows.push(row(
            COMMAND.into(),
            t.says("Notifications", "알림"),
            t.says("needs you, unread", "확인할 것, 읽지 않음"),
            Spot::Notifications,
            None,
        ));
    }
    for (named, reached) in &reached {
        if headless {
            let spot = Spot::Account;
            rows.push(row(
                COMMAND.into(),
                t.says("Account", "계정"),
                Words::default(),
                spot,
                Some(named.clone()),
            ));
        }
        if reached.without_an_account {
            let spot = Spot::CreateAccount;
            let title = t.says("Create account", "계정 만들기");
            rows.push(row(
                COMMAND.into(),
                title,
                Words::default(),
                spot,
                Some(named.clone()),
            ));
        }
    }
    if reached.iter().any(|(_, reached)| reached.keyed) {
        rows.push(row(
            COMMAND.into(),
            t.says("Lock", "잠그기"),
            t.says("this device's key", "이 기기의 키"),
            Spot::Lock,
            None,
        ));
    }
    if let Some(Arranges { alone }) = desk {
        let alone = alone.map(|alone| {
            let title = match alone {
                false => t.says("Show only this window", "이 창만 보기"),
                true => t.says("Show the split again", "나눠 보기로 돌아가기"),
            };
            (title, Spot::Alone(alone))
        });
        let sides = [
            (t.says("Split left", "왼쪽으로 나누기"), Side::Left),
            (t.says("Split right", "오른쪽으로 나누기"), Side::Right),
            (t.says("Split up", "위로 나누기"), Side::Top),
            (t.says("Split down", "아래로 나누기"), Side::Bottom),
        ];
        let sides = sides.map(|(title, side)| (title, Spot::Side(side)));
        for (title, spot) in alone.into_iter().chain(sides) {
            let meta = t.says("this desk", "이 데스크");
            rows.push(row(COMMAND.into(), title, meta, spot, None));
        }
    }
    if let Some((key, on)) = on_top {
        let state = match on {
            true => t.says("on", "켜짐"),
            false => t.says("off", "꺼짐"),
        };
        rows.push(row(
            COMMAND.into(),
            t.says("Keep on top", "항상 위에"),
            t.says(format!("this window, {state}"), format!("이 창, {state}")),
            Spot::KeepOnTop(key),
            None,
        ));
    }
    for (title, mode) in [
        (
            t.says("Light appearance", "밝은 모양"),
            crate::backend::Appearance::Light,
        ),
        (
            t.says("Dark appearance", "어두운 모양"),
            crate::backend::Appearance::Dark,
        ),
        (
            t.says("Match the system's appearance", "시스템 모양 따르기"),
            crate::backend::Appearance::System,
        ),
    ] {
        let spot = Spot::Appearance(mode);
        rows.push(row(COMMAND.into(), title, Words::default(), spot, None));
    }
    for action in ducktape_host::session::SWITCHER_TAIL {
        let title = match action {
            NetworkAction::Manage => t.says("Manage networks…", "네트워크 관리…"),
            _ => t.says("Add a network…", "네트워크 추가…"),
        };
        let spot = Spot::Network(action);
        rows.push(row(COMMAND.into(), title, Words::default(), spot, None));
    }
    OnOffer {
        networks: offered,
        own: rows,
    }
}

/// The rows of the app gateway's list, which no view lays out: those the query fits, the best fit
/// first, in the order they are offered in otherwise.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn best_first(query: &str, offered: OnOffer) -> Vec<SpotRow> {
    let folded = ::words::fold(query.trim());
    let mut rows: Vec<SpotRow> = offered.rows().filter(|row| fits(&folded, row)).collect();
    if !folded.is_empty() {
        rows.sort_by_key(|row| std::cmp::Reverse(Fit::of(&folded, &row.title, &row.meta)));
    }
    rows
}

/// Whether a row fits what was typed, folded; every row fits nothing typed.
fn fits(folded: &str, row: &SpotRow) -> bool {
    folded.is_empty() || Fit::of(folded, &row.title, &row.meta).is_some()
}

impl SpotlightState {
    pub(crate) fn filling(&self) -> Option<&ActSpot> {
        match &self.filling.as_ref()?.spot {
            Spot::Act(act) => Some(act),
            _ => None,
        }
    }

    fn take_value(&mut self) -> Option<Picked> {
        let value = self.query.clone();
        let Some(Picked {
            spot: Spot::Act(act),
            ..
        }) = self.filling.as_mut()
        else {
            return None;
        };
        act.values.push(value);
        let asks_more = act.asked().is_some();
        self.typed(String::new());
        match asks_more {
            true => None,
            false => self.filling.take(),
        }
    }

    /// What the typed text finds among the rows on offer, and what was found of it so far in what
    /// people wrote on each network: a message or a page that no row on offer opens already.
    pub(crate) fn found(&self, offered: OnOffer, chain_in_front: &str) -> Found {
        let text = self.query.trim();
        let folded = ::words::fold(text);
        let OnOffer {
            mut networks,
            mut own,
        } = offered;
        own.retain(|row| fits(&folded, row));
        for (_, rows) in &mut networks {
            rows.retain(|row| fits(&folded, row));
        }
        let listed = networks.iter().flat_map(|(_, rows)| rows);
        let links = listed.filter(|row| matches!(row.spot, Spot::Link(_)));
        let opened: Vec<Spot> = links.map(|row| row.spot.clone()).collect();
        let theirs = networks.into_iter().map(|(network, rows)| {
            let mut sections = vec![Section { title: None, rows }];
            if self.searches_bodies() {
                sections.extend(self.bodies(&network, &opened));
            }
            let answer = self.answer_of(&network.chain);
            Source {
                in_front: network.chain == chain_in_front,
                searching: answer.is_out & answer.bodies.is_none(),
                earlier: answer.is_out & answer.bodies.is_some(),
                missed: answer.missed(),
                sections,
            }
        });
        let own = Source {
            in_front: false,
            searching: false,
            earlier: false,
            missed: false,
            sections: vec![Section {
                title: None,
                rows: own,
            }],
        };
        Found {
            text: text.to_owned(),
            sources: theirs.chain([own]).collect(),
        }
    }

    fn answer_of(&self, chain: &str) -> Answer<'_> {
        if !self.searches_bodies() {
            return Answer::default();
        }
        let mut asked = self.searched.networks.iter();
        let search = asked.find(|(on, _)| on == chain).map(|(_, search)| search);
        let is_asked = self.searched.text == self.query.trim();
        Answer {
            bodies: search.and_then(|search| search.answered.as_ref()),
            is_out: !is_asked | search.is_some_and(|search| search.is_out),
        }
    }

    /// The messages `network` answered, then its pages: each part stands though nothing is in it,
    /// so every network's stand in one order.
    fn bodies(&self, network: &RowNetwork, opened: &[Spot]) -> [Section; 2] {
        let bodies = self.answer_of(&network.chain).bodies;
        let section = |title, kind: Both<&'static str>, found: Option<&Vec<Body>>| {
            let rows = found.into_iter().flatten().map(|found| SpotRow {
                kind: kind.into(),
                title: Words::as_is(found.title.clone()),
                meta: Words::as_is(found.meta.clone()),
                spot: Spot::Link(found.link.clone()),
                held: false,
                network: Some(network.clone()),
            });
            Section {
                title: Some(title),
                rows: rows.filter(|row| !opened.contains(&row.spot)).collect(),
            }
        };
        let messages = bodies.and_then(|bodies| bodies.messages.as_ref().ok());
        let pages = bodies.and_then(|bodies| bodies.pages.as_ref().ok());
        [
            section(MESSAGES, MESSAGE, messages),
            section(PAGES, PAGE, pages),
        ]
    }

    fn typed(&mut self, query: String) {
        self.query = query;
        if self.query.trim().is_empty() {
            self.searched = Searched::default();
        }
        self.pick = None;
        self.menu = None;
        let sending = matches!(self.asking, Asking::Sending { .. });
        if !sending {
            self.asking = Asking::Typing;
        }
    }

    fn open_in(&mut self, mode: Mode) {
        self.typed(String::new());
        self.filling = None;
        self.mode = mode;
    }

    fn turned_to(&mut self, mode: Mode) {
        self.mode = mode;
        self.menu = None;
    }

    fn menu_moved(&mut self, down: bool, rows: usize) {
        let at = self.menu.unwrap_or_default();
        self.menu = Some(match (down, rows) {
            (_, 0) => 0,
            (true, rows) => (at + 1).min(rows - 1),
            (false, _) => at.saturating_sub(1),
        });
    }

    /// The message id the next send goes under: the one whose answer went missing, so a
    /// second send of it is the same message.
    pub(crate) fn message_id(&self) -> Option<String> {
        match &self.asking {
            Asking::Unknown { message_id, .. } => Some(message_id.clone()),
            _ => None,
        }
    }

    fn land(&mut self, message_id: &str, asked: &Asked) {
        let ours =
            matches!(&self.asking, Asking::Sending { message_id: sent } if sent == message_id);
        if !ours {
            return;
        }
        self.asking = match asked {
            Asked::Opened(_) => Asking::Typing,
            Asked::Refused(said) => Asking::Refused(said.clone()),
            Asked::Unknown(said) => Asking::Unknown {
                message_id: message_id.to_owned(),
                said: said.clone(),
            },
        };
    }

    /// The text to search message and page bodies for now: Search's typed text, when it holds
    /// more than spaces and is not the text searched last.
    pub(crate) fn to_search(&self) -> Option<String> {
        let text = self.query.trim();
        let wanted = self.searches_bodies() & (self.searched.text != text);
        wanted.then(|| text.to_owned())
    }

    pub(crate) fn searches_bodies(&self) -> bool {
        (self.mode == Mode::Search) & !self.query.trim().is_empty()
    }

    fn search(&mut self, text: String, chains: Vec<String>) {
        let mut before = std::mem::take(&mut self.searched.networks);
        let networks = chains.into_iter().map(|chain| {
            let at = before.iter().position(|(on, _)| *on == chain);
            let answered = at.and_then(|at| before.swap_remove(at).1.answered);
            let search = Search {
                answered,
                is_out: true,
            };
            (chain, search)
        });
        let networks = networks.collect();
        self.searched = Searched { text, networks };
    }

    fn stopped(&mut self) {
        let unanswered = (self.searched.networks.iter()).any(|(_, search)| search.is_out);
        if unanswered {
            self.searched = Searched::default();
        }
    }

    fn land_bodies(&mut self, text: &str, chain: &str, bodies: Bodies) {
        if self.searched.text != text {
            return;
        }
        let asked = (self.searched.networks.iter_mut()).find(|(on, _)| on == chain);
        if let Some((_, search)) = asked {
            *search = Search {
                answered: Some(bodies),
                is_out: false,
            };
        }
    }
}

/// What a network's search of its messages and pages has to show, and whether its answer to the text
/// typed now is still to come: then what it has is what an earlier text found.
#[derive(Default)]
struct Answer<'a> {
    bodies: Option<&'a Bodies>,
    is_out: bool,
}

impl Answer<'_> {
    fn missed(&self) -> bool {
        (self.bodies).is_some_and(|bodies| bodies.messages.is_err() | bodies.pages.is_err())
    }
}

/// The key Spotlight's recent list keeps an ask under, with the chain asked on.
pub(crate) const ASK: &str = "ask";

/// A network Ask can send to: its chain and name, whether its node answers now, the agents
/// harness says the account may ask there (none while reading, or why they could not be
/// read), and the one picked on it in the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskNetwork {
    pub(crate) chain: String,
    pub(crate) label: String,
    pub(crate) connected: bool,
    pub(crate) agents: Option<Result<Vec<AskableAgent>, Phrase>>,
    pub(crate) picked: Option<u64>,
}

impl AskNetwork {
    /// The agent an ask here goes to: the one picked while harness still lists it, else the
    /// first harness lists.
    pub(crate) fn chosen(&self) -> Option<u64> {
        let Some(Ok(agents)) = &self.agents else {
            return None;
        };
        let listed = |agent: &u64| agents.iter().any(|askable| askable.agent == *agent);
        self.picked
            .filter(listed)
            .or_else(|| agents.first().map(|askable| askable.agent))
    }
}

/// What Ask draws: every network it can send to, and the one its chip names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskDrawn {
    pub(crate) networks: Vec<AskNetwork>,
    pub(crate) at: usize,
}

/// One row of the chip's menu: an agent of a network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentRow {
    pub(crate) chain: String,
    pub(crate) network: String,
    pub(crate) agent: AskableAgent,
    pub(crate) chosen: bool,
}

impl AskDrawn {
    /// The chip's network: the one picked in the menu, else the one asked on last, else the
    /// first; nothing with no network to send to.
    pub(crate) fn of(
        networks: Vec<AskNetwork>,
        picked: Option<&str>,
        recent: &SpotlightRecent,
    ) -> Option<Self> {
        if networks.is_empty() {
            return None;
        }
        let held = |chain: &str| networks.iter().position(|network| network.chain == chain);
        let asked_last = (recent.rows.iter())
            .filter(|row| row.key == ASK)
            .find_map(|row| held(row.chain.as_deref()?));
        let at = picked.and_then(held).or(asked_last).unwrap_or_default();
        Some(Self { networks, at })
    }

    pub(crate) fn network(&self) -> &AskNetwork {
        &self.networks[self.at]
    }

    /// The agent an ask goes to now: the chip network's quickchat agent.
    pub(crate) fn agent(&self) -> Option<(String, u64)> {
        let network = self.network();
        Some((network.chain.clone(), network.chosen()?))
    }

    /// The chip's words: the agent and its network, or what is missing.
    pub(crate) fn chip(&self, t: Tongue) -> Words {
        let network = self.network();
        let Some(chosen) = network.chosen() else {
            return t.says("Choose agent", "에이전트 선택");
        };
        let named = (network.agents.as_ref())
            .and_then(|read| read.as_ref().ok())
            .and_then(|agents| agents.iter().find(|agent| agent.agent == chosen))
            .map(|agent| Words::as_is(agent.name.clone()))
            .unwrap_or_else(|| t.says(format!("account {chosen}"), format!("계정 {chosen}")));
        Words::as_is(format!("{named} \u{b7} {}", network.label))
    }

    /// The menu's rows, network by network in their order.
    pub(crate) fn menu(&self) -> Vec<AgentRow> {
        let mut rows = Vec::new();
        for network in &self.networks {
            let Some(Ok(agents)) = &network.agents else {
                continue;
            };
            let chosen = network.chosen();
            rows.extend(agents.iter().map(|agent| AgentRow {
                chain: network.chain.clone(),
                network: network.label.clone(),
                agent: agent.clone(),
                chosen: chosen == Some(agent.agent),
            }));
        }
        rows
    }

    /// Where the menu opens: on the chip's agent, else its first row.
    pub(crate) fn menu_start(&self) -> usize {
        let chosen = self.agent();
        (self.menu().iter())
            .position(|row| Some((row.chain.clone(), row.agent.agent)) == chosen)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Prep;

    fn row(title: &str, meta: &str, spot: Spot) -> SpotRow {
        SpotRow {
            kind: COMMAND.into(),
            title: Words::as_is(title.to_owned()),
            meta: Words::as_is(meta.to_owned()),
            spot,
            held: false,
            network: None,
        }
    }

    fn on(network: &str, row: SpotRow) -> SpotRow {
        SpotRow {
            network: Some(RowNetwork {
                chain: format!("{network}-chain"),
                label: network.to_owned(),
                connected: true,
            }),
            ..row
        }
    }

    fn link(at: &str) -> Spot {
        Spot::Link(format!("duck://test/{at}"))
    }

    fn offered(own: Vec<SpotRow>) -> OnOffer {
        OnOffer {
            networks: Vec::new(),
            own,
        }
    }

    fn titles(rows: &[SpotRow]) -> Vec<&str> {
        rows.iter().map(|row| row.title.as_str()).collect()
    }

    fn rail_row(program: &'static str, label: &str, ships: Ships) -> RailRow {
        RailRow {
            program,
            label: label.to_owned(),
            icon: String::new(),
            tint: Default::default(),
            group: None,
            description: String::new(),
            note: None,
            ships,
            prep: Prep::Settled,
            door: crate::runtime::Door::Rail,
        }
    }

    fn named(rows: &[SpotRow]) -> Vec<(&str, Option<&str>)> {
        (rows.iter())
            .map(|row| {
                let network = row.network.as_ref().map(|network| network.label.as_str());
                (row.title.as_str(), network)
            })
            .collect()
    }

    #[test]
    fn every_connected_network_lists_its_views_by_its_name_and_the_apps_commands_come_once() {
        let duckpond = [
            rail_row("chat", "Chat", Ships::View),
            rail_row("access", "access", Ships::Unknown),
            rail_row("blobs", "blobs", Ships::Nothing),
            RailRow {
                door: crate::runtime::Door::LinksOnly,
                ..rail_row("conversations", "Conversations", Ships::View)
            },
        ];
        let acme = [
            rail_row("chat", "Chat", Ships::View),
            rail_row("forge", "Forge", Ships::View),
        ];
        let network = |label: &str, reached| SpotNetwork {
            label: label.to_owned(),
            host: format!("{label}.example"),
            node: format!("https://{label}.example"),
            reached,
        };
        let reached = |chain: &str, rail, keyed, without_an_account| Reached {
            chain: chain.to_owned(),
            connected: true,
            rail,
            findable: Vec::new(),
            acts: Vec::new(),
            keyed,
            without_an_account,
            held: Vec::new(),
        };
        let networks = [
            network(
                "duckpond",
                Some(reached("duckpond-chain", &duckpond[..], true, false)),
            ),
            network("acme", Some(reached("acme-chain", &acme[..], true, true))),
            network("zeta", None),
        ];
        let offered = listed(&networks, Tongue::English, false, None, None);
        let rows: Vec<SpotRow> = offered.rows().collect();
        let programs: Vec<_> = (rows.iter())
            .filter(|row| row.kind == PROGRAM.into())
            .cloned()
            .collect();
        assert_eq!(
            named(&programs),
            [
                ("Chat", Some("duckpond")),
                ("Chat", Some("acme")),
                ("Forge", Some("acme"))
            ],
            "a view still coming, a program with none and a view with no door of its own stay out"
        );
        let networks_rows: Vec<_> = (rows.iter())
            .filter(|row| row.kind == NETWORK.into())
            .map(|row| (row.title.as_str(), row.meta.as_str(), row.network.is_none()))
            .collect();
        assert_eq!(
            networks_rows,
            [
                ("duckpond", "duckpond.example", true),
                ("acme", "acme.example", true),
                ("zeta", "not connected", true)
            ]
        );
        let commands: Vec<_> = (rows.iter())
            .filter(|row| row.kind == COMMAND.into())
            .cloned()
            .collect();
        let count = |title: &str| commands.iter().filter(|row| row.title == title).count();
        assert_eq!(
            (count("Help"), count("Lock"), count("Ducktape settings")),
            (1, 1, 1)
        );
        assert_eq!(
            (commands.iter())
                .filter(|row| row.network.is_some())
                .map(|row| (
                    row.title.as_str(),
                    row.network.as_ref().map(|it| it.label.as_str())
                ))
                .collect::<Vec<_>>(),
            [("Create account", Some("acme"))],
            "only acme's key holds no account on its network"
        );
        assert_eq!(count("Account"), 0, "the console's own menu holds it");
        assert_eq!(
            count("Show only this window") + count("Split right") + count("Keep on top"),
            0,
            "no window in front"
        );
    }

    #[test]
    fn with_no_network_connected_only_the_networks_and_the_apps_commands_are_listed() {
        let networks = [SpotNetwork {
            label: "duckpond".into(),
            host: "duckpond.example".into(),
            node: "https://duckpond.example".into(),
            reached: None,
        }];
        let offered = listed(&networks, Tongue::English, true, None, None);
        let rows: Vec<SpotRow> = offered.rows().collect();
        assert!(rows.iter().all(|row| row.network.is_none()));
        assert!(
            rows.iter()
                .all(|row| row.title != "Lock" && row.title != "Account")
        );
        assert_eq!(
            rows[0].spot,
            Spot::Network(NetworkAction::Switch("https://duckpond.example".into()))
        );
        assert!(rows.iter().any(|row| row.spot == Spot::Notifications));
    }

    #[test]
    fn an_offered_item_is_named_by_the_program_its_link_names_not_the_view_that_offered_it() {
        let rail = [rail_row("ducktape-industries/task", "Tasks", Ships::View)];
        let chain = ducklink::ChainId::of("search", &[0; 32])
            .unwrap()
            .to_string();
        let task = ducklink::mint(&chain, "ducktape-industries/task", &["1594"]).unwrap();
        let page = ducklink::mint(&chain, "ducktape-industries/pages", &["1797461594"]).unwrap();
        assert_eq!(owner_of(&rail, &task), "Tasks");
        assert_eq!(owner_of(&rail, &page), "ducktape-industries/pages");
        assert_eq!(owner_of(&rail, "not a link"), "");
    }

    #[test]
    fn a_picked_row_names_its_network_and_a_row_of_the_whole_app_names_none() {
        let chat = on("acme", row("Chat", "", Spot::Open("chat")));
        assert_eq!(
            chat.picked(),
            Picked {
                chain: Some("acme-chain".into()),
                spot: Spot::Open("chat")
            }
        );
        let help = row("Help", "", Spot::Help);
        assert_eq!(
            help.picked(),
            Picked {
                chain: None,
                spot: Spot::Help
            }
        );
    }

    #[test]
    fn the_gateways_list_ranks_the_title_start_then_a_word_start_then_fragments_then_the_caption() {
        let rows = vec![
            row("Reset layout", "", link("a")),
            row("Help", "keys and the desk", link("b")),
            row("Lock", "set up the key", link("c")),
            row("Ducktape settings", "theme, networks", link("d")),
            row("Settings › Model accounts", "", link("e")),
        ];
        assert_eq!(
            titles(&best_first(" Set ", offered(rows))),
            [
                "Settings › Model accounts",
                "Ducktape settings",
                "Reset layout",
                "Lock"
            ]
        );
    }

    #[test]
    fn spaced_fragments_find_a_title_in_order_and_nothing_out_of_order() {
        let rows = vec![
            row("Ducktape settings", "", link("a")),
            row("Help", "", link("b")),
            row("Settings for Ducktape", "", link("c")),
        ];
        let found = best_first("dk set", offered(rows));
        assert_eq!(titles(&found), ["Ducktape settings"]);
    }

    #[test]
    fn equal_fits_stand_in_the_gateways_list_as_offered_each_networks_before_the_apps_own() {
        let of = |label: &str| {
            let row = on(label, row("Chat", "", Spot::Open("chat")));
            (row.network.clone().expect("its network"), vec![row])
        };
        let offered = || OnOffer {
            networks: vec![of("duckpond"), of("acme")],
            own: vec![row("Chat colours", "", link("a"))],
        };
        let listed = [
            ("Chat", Some("duckpond")),
            ("Chat", Some("acme")),
            ("Chat colours", None),
        ];
        assert_eq!(named(&best_first("chat", offered())), listed);
        assert_eq!(named(&best_first("", offered())), listed);
    }

    #[test]
    fn a_rows_key_is_fixed_in_code_and_never_its_title() {
        assert_eq!(Spot::Open("chat").key(), "program/chat");
        assert_eq!(Spot::Another("chat").key(), "program/chat");
        assert_eq!(
            Spot::Network(NetworkAction::Switch("https://a".into())).key(),
            "network/https://a"
        );
        assert_eq!(
            Spot::Appearance(crate::backend::Appearance::Dark).key(),
            "appearance/dark"
        );
        assert_eq!(link("page/7").key(), "duck://test/page/7");
        assert_eq!(Spot::Network(NetworkAction::Add).key(), "add-network");
        assert_eq!(
            Spot::Network(NetworkAction::Manage).key(),
            "manage-networks"
        );
    }
}

#[cfg(test)]
mod ask_tests {
    use super::*;
    use ducktape_host::backend::RecentRow;

    fn agent(number: u64, name: &str) -> AskableAgent {
        AskableAgent {
            agent: number,
            name: name.into(),
        }
    }

    fn network(chain: &str, agents: &[(u64, &str)], picked: Option<u64>) -> AskNetwork {
        AskNetwork {
            chain: chain.into(),
            label: format!("{chain} net"),
            connected: true,
            agents: Some(Ok(agents.iter().map(|(n, name)| agent(*n, name)).collect())),
            picked,
        }
    }

    fn asked_on(chains: &[&str]) -> SpotlightRecent {
        SpotlightRecent {
            rows: (chains.iter())
                .map(|chain| RecentRow {
                    chain: Some((*chain).into()),
                    key: ASK.into(),
                    count: 1,
                })
                .collect(),
        }
    }

    fn two() -> Vec<AskNetwork> {
        vec![
            network("a", &[(21, "tech"), (17, "chief")], Some(21)),
            network("b", &[(5, "ops")], None),
        ]
    }

    #[test]
    fn the_chip_names_the_network_asked_on_last_then_the_first() {
        let drawn = AskDrawn::of(two(), None, &asked_on(&["b", "a"])).unwrap();
        assert_eq!(drawn.at, 1);
        assert_eq!(drawn.chip(Tongue::English), "ops \u{b7} b net");
        assert_eq!(drawn.agent(), Some(("b".into(), 5)));
        let drawn = AskDrawn::of(two(), None, &SpotlightRecent::default()).unwrap();
        assert_eq!(drawn.at, 0);
        assert_eq!(drawn.chip(Tongue::English), "tech \u{b7} a net");
        assert_eq!(drawn.agent(), Some(("a".into(), 21)));
    }

    #[test]
    fn a_network_picked_in_the_menu_wins_and_a_gone_one_falls_back() {
        let drawn = AskDrawn::of(two(), Some("a"), &asked_on(&["b"])).unwrap();
        assert_eq!(drawn.at, 0);
        let drawn = AskDrawn::of(two(), Some("gone"), &asked_on(&["gone", "b"])).unwrap();
        assert_eq!(drawn.at, 1);
        assert_eq!(AskDrawn::of(Vec::new(), None, &asked_on(&["a"])), None);
    }

    #[test]
    fn the_menu_lists_every_read_networks_agents_and_opens_on_the_chips() {
        let mut networks = two();
        networks.push(AskNetwork {
            agents: None,
            ..network("c", &[], None)
        });
        let drawn = AskDrawn::of(networks, None, &SpotlightRecent::default()).unwrap();
        let menu = drawn.menu();
        let named: Vec<(&str, u64, bool)> = (menu.iter())
            .map(|row| (row.chain.as_str(), row.agent.agent, row.chosen))
            .collect();
        assert_eq!(named, [("a", 21, true), ("a", 17, false), ("b", 5, true)]);
        assert_eq!(drawn.menu_start(), 0);
    }

    #[test]
    fn a_picked_agent_harness_no_longer_lists_falls_to_its_first() {
        let kept = network("a", &[(21, "tech"), (17, "chief")], Some(17));
        assert_eq!(kept.chosen(), Some(17));
        let gone = network("a", &[(21, "tech")], Some(17));
        assert_eq!(gone.chosen(), Some(21));
        let unread = AskNetwork {
            agents: None,
            ..network("a", &[], Some(17))
        };
        assert_eq!(unread.chosen(), None);
        assert_eq!(network("a", &[], None).chosen(), None);
    }

    #[test]
    fn only_the_send_in_flight_lands_and_a_lost_answer_keeps_its_id() {
        let mut state = SpotlightState {
            asking: Asking::Sending {
                message_id: "m1".into(),
            },
            ..SpotlightState::default()
        };
        state.land("m0", &Asked::Opened(3));
        assert!(matches!(state.asking, Asking::Sending { .. }));
        state.land("m1", &Asked::Unknown(Phrase::as_is("no answer")));
        assert_eq!(state.message_id(), Some("m1".into()));
        state.typed("edited".into());
        assert_eq!(state.asking, Asking::Typing);
        assert_eq!(state.message_id(), None);
    }

    #[test]
    fn a_refusal_keeps_the_text_and_typing_clears_it() {
        let mut state = SpotlightState {
            query: "why".into(),
            asking: Asking::Sending {
                message_id: "m1".into(),
            },
            ..SpotlightState::default()
        };
        state.land("m1", &Asked::Refused(Phrase::as_is("not an agent")));
        assert_eq!(state.asking, Asking::Refused(Phrase::as_is("not an agent")));
        assert_eq!(state.query, "why");
        state.typed("why?".into());
        assert_eq!(state.asking, Asking::Typing);
    }

    #[test]
    fn tab_flips_the_mode_and_closes_the_menu_and_opening_clears_the_text() {
        let mut state = SpotlightState {
            query: "old".into(),
            menu: Some(2),
            ..SpotlightState::default()
        };
        state.turned_to(Mode::Ask);
        assert_eq!((state.mode, state.menu), (Mode::Ask, None));
        state.turned_to(Mode::Search);
        assert_eq!(state.mode, Mode::Search);
        state.open_in(Mode::Ask);
        assert_eq!((state.mode, state.query.as_str()), (Mode::Ask, ""));
    }

    #[test]
    fn the_menu_moves_within_its_rows() {
        let mut state = SpotlightState::default();
        state.menu_moved(true, 3);
        state.menu_moved(true, 3);
        state.menu_moved(true, 3);
        assert_eq!(state.menu, Some(2));
        state.menu_moved(false, 3);
        assert_eq!(state.menu, Some(1));
    }
}

#[cfg(test)]
mod body_tests {
    use super::*;

    fn network(chain: &str) -> RowNetwork {
        RowNetwork {
            chain: chain.to_owned(),
            label: chain.to_uppercase(),
            connected: true,
        }
    }

    fn body(title: &str, link: &str) -> Body {
        Body {
            title: title.to_owned(),
            meta: String::new(),
            link: link.to_owned(),
        }
    }

    fn bodies(messages: &[Body], pages: &[Body]) -> Bodies {
        Bodies {
            messages: Ok(messages.to_vec()),
            pages: Ok(pages.to_vec()),
        }
    }

    fn searching(query: &str, chains: &[&str]) -> SpotlightState {
        let mut state = SpotlightState::default();
        state.typed(query.to_owned());
        let text = state.to_search().expect("a text to search");
        state.search(text, chains.iter().map(|chain| chain.to_string()).collect());
        state
    }

    fn row(title: &str, spot: Spot, network: Option<RowNetwork>) -> SpotRow {
        SpotRow {
            kind: Phrase::as_is("Pages"),
            title: Words::as_is(title.to_owned()),
            meta: Words::default(),
            spot,
            held: false,
            network,
        }
    }

    /// Nothing of its own on offer from each of `chains`.
    fn from(chains: &[&str]) -> OnOffer {
        let networks = chains.iter().map(|chain| (network(chain), Vec::new()));
        OnOffer {
            networks: networks.collect(),
            own: Vec::new(),
        }
    }

    fn in_sections(source: &Source) -> Vec<(Option<Both<&'static str>>, Vec<&str>)> {
        let sections = source.sections.iter();
        sections
            .map(|section| {
                let titles = section.rows.iter().map(|row| row.title.as_str());
                (section.title, titles.collect())
            })
            .collect()
    }

    #[test]
    fn search_mode_searches_a_typed_word_once_and_ask_searches_nothing() {
        let mut state = SpotlightState::default();
        state.typed("  ".to_owned());
        assert_eq!(state.to_search(), None);
        state.typed(" plan ".to_owned());
        assert_eq!(state.to_search().as_deref(), Some("plan"));
        state.search("plan".to_owned(), vec!["a".to_owned()]);
        assert_eq!(state.to_search(), None);
        state.typed("plans".to_owned());
        assert_eq!(state.to_search().as_deref(), Some("plans"));
        state.turned_to(Mode::Ask);
        assert_eq!(state.to_search(), None);
        state.turned_to(Mode::Search);
        assert_eq!(state.to_search().as_deref(), Some("plans"));
    }

    #[test]
    fn each_network_says_by_itself_that_it_still_searches_and_that_it_missed_some() {
        let how = |state: &SpotlightState| {
            let found = state.found(from(&["a", "b"]), "");
            let how = found.sources.iter().map(|it| (it.searching, it.missed));
            how.collect::<Vec<_>>()
        };
        let mut state = SpotlightState::default();
        let quiet = (false, false);
        assert_eq!(how(&state), [quiet; 3], "nothing is typed");
        state.typed("plan".to_owned());
        assert_eq!(
            how(&state),
            [(true, false), (true, false), quiet],
            "typed, and not asked yet; the app itself has no such search"
        );
        let mut state = searching("plan", &["a", "b"]);
        state.land_bodies("plan", "a", bodies(&[], &[]));
        assert_eq!(how(&state), [quiet, (true, false), quiet]);
        let refused = Bodies {
            messages: Ok(Vec::new()),
            pages: Err("refused".to_owned()),
        };
        state.land_bodies("plan", "b", refused);
        assert_eq!(how(&state), [quiet, (false, true), quiet]);
        let alone = searching("plan", &["a"]);
        assert!(
            !alone.found(from(&["c"]), "").sources[0].searching,
            "c is not there to ask"
        );
    }

    #[test]
    fn an_answer_lands_only_for_the_text_it_answers() {
        let mut state = searching("plan", &["a", "b"]);
        let old = bodies(&[body("old", "duck://a/old")], &[]);
        state.land_bodies("pla", "a", old);
        let on = |state: &SpotlightState, at: usize| state.searched.networks[at].1.clone();
        let asked = Search {
            answered: None,
            is_out: true,
        };
        assert_eq!(on(&state, 0), asked);
        let new = bodies(&[body("new", "duck://a/new")], &[]);
        state.land_bodies("plan", "a", new.clone());
        let landed = Search {
            answered: Some(new),
            is_out: false,
        };
        assert_eq!(on(&state, 0), landed);
        assert_eq!(on(&state, 1), asked);
    }

    #[test]
    fn each_networks_messages_and_pages_stand_under_their_names_on_their_network() {
        let mut state = searching("plan", &["a", "b"]);
        let on_a = bodies(&[body("m1", "duck://a/m1")], &[body("p1", "duck://a/p1")]);
        state.land_bodies("plan", "a", on_a);
        let on_b = Bodies {
            messages: Err("refused".to_owned()),
            pages: Ok(vec![body("p2", "duck://b/p2")]),
        };
        state.land_bodies("plan", "b", on_b);
        let found = state.found(from(&["a", "b"]), "b");
        assert_eq!(found.text, "plan");
        let in_front: Vec<bool> = found.sources.iter().map(|it| it.in_front).collect();
        assert_eq!(in_front, [false, true, false]);
        assert_eq!(
            in_sections(&found.sources[0]),
            [
                (None, vec![]),
                (Some(MESSAGES), vec!["m1"]),
                (Some(PAGES), vec!["p1"])
            ]
        );
        assert_eq!(
            in_sections(&found.sources[1]),
            [
                (None, vec![]),
                (Some(MESSAGES), vec![]),
                (Some(PAGES), vec!["p2"])
            ]
        );
        assert_eq!(in_sections(&found.sources[2]), [(None, vec![])], "the app");
        let message = &found.sources[0].sections[1].rows[0];
        assert_eq!(message.spot, Spot::Link("duck://a/m1".to_owned()));
        assert_eq!(message.kind, MESSAGE.into());
        assert_eq!(message.chain(), Some("a"));
    }

    #[test]
    fn only_a_row_the_text_fits_is_found_and_the_others_keep_the_order_they_came_in() {
        let mut state = SpotlightState::default();
        state.typed(" plan ".to_owned());
        let link = |at: &str| Spot::Link(format!("duck://a/{at}"));
        let on_a = |title: &str, at: &str| row(title, link(at), Some(network("a")));
        let offered = OnOffer {
            networks: vec![(
                network("a"),
                vec![on_a("My plan", "1"), on_a("Board", "2"), on_a("Plans", "3")],
            )],
            own: vec![row("Help", Spot::Help, None)],
        };
        let found = state.found(offered, "a");
        assert_eq!(in_sections(&found.sources[0])[0].1, ["My plan", "Plans"]);
        assert_eq!(in_sections(&found.sources[1])[0].1, [""; 0]);
    }

    #[test]
    fn a_body_a_listed_row_already_opens_is_left_out() {
        let mut state = searching("plan", &["a"]);
        let on_a = bodies(
            &[],
            &[body("Plans", "duck://a/42"), body("ship", "duck://a/42/7")],
        );
        state.land_bodies("plan", "a", on_a);
        let plans = row(
            "Plans",
            Spot::Link("duck://a/42".to_owned()),
            Some(network("a")),
        );
        let offered = OnOffer {
            networks: vec![(network("a"), vec![plans])],
            own: Vec::new(),
        };
        let found = state.found(offered, "");
        assert_eq!(
            in_sections(&found.sources[0]),
            [
                (None, vec!["Plans"]),
                (Some(MESSAGES), vec![]),
                (Some(PAGES), vec!["ship"])
            ]
        );
    }

    /// How many messages each of "a" and "b" shows, whether it says that it searches, and whether an
    /// earlier text found what it shows.
    fn shown(state: &SpotlightState) -> [(usize, bool, bool); 2] {
        let found = state.found(from(&["a", "b"]), "");
        [0, 1].map(|at| {
            let on = &found.sources[at];
            (on.sections[1].rows.len(), on.searching, on.earlier)
        })
    }

    fn found_one_and_none() -> SpotlightState {
        let mut state = searching("laun", &["a", "b"]);
        let on_a = bodies(&[body("m1", "duck://a/m1")], &[]);
        state.land_bodies("laun", "a", on_a);
        state.land_bodies("laun", "b", bodies(&[], &[]));
        assert_eq!(shown(&state), [(1, false, false), (0, false, false)]);
        state
    }

    #[test]
    fn what_the_last_text_found_stands_until_its_network_answers_the_text_typed() {
        let mut state = found_one_and_none();
        let standing = [(1, false, true), (0, false, true)];
        for text in ["launc", "launch"] {
            state.typed(text.to_owned());
            assert_eq!(shown(&state), standing, "{text}, not asked yet");
            state.search(text.to_owned(), vec!["b".to_owned(), "a".to_owned()]);
            assert_eq!(shown(&state), standing, "{text}, asked");
        }
        state.land_bodies("launc", "a", bodies(&[], &[]));
        assert_eq!(shown(&state), standing, "an answer to no text typed now");
        state.land_bodies("launch", "a", bodies(&[], &[]));
        assert_eq!(shown(&state), [(0, false, false), (0, false, true)]);
    }

    #[test]
    fn a_field_that_was_emptied_shows_nothing_of_what_was_found_before() {
        let mut state = found_one_and_none();
        state.typed(String::new());
        state.typed("x".to_owned());
        assert_eq!(shown(&state), [(0, true, false); 2]);
    }
}

#[cfg(test)]
mod opening_tests {
    use super::*;

    #[test]
    fn each_opening_searches_its_texts_anew() {
        let mut state = SpotlightState::default();
        state.typed("plan".to_owned());
        let text = state.to_search().expect("a text to search");
        state.search(text, vec!["a".to_owned()]);
        assert_eq!(state.to_search(), None);
        state.open_in(Mode::Search);
        assert_eq!(state.searched, Searched::default());
        state.typed("plan".to_owned());
        assert_eq!(state.to_search().as_deref(), Some("plan"));
    }
}

#[cfg(test)]
mod act_tests {
    use super::*;
    use crate::shell::entities::overlays::{act_key, act_of_key};

    fn renaming() -> Picked {
        Picked {
            chain: Some("pond-chain".into()),
            spot: Spot::Act(ActSpot {
                chain: "pond-chain".into(),
                instance: 4,
                key: 9,
                title: "Rename · Plans".into(),
                inputs: vec![
                    ("title".into(), "The new title".into()),
                    ("note".into(), "Why it changed".into()),
                ],
                values: Vec::new(),
            }),
        }
    }

    fn filling() -> SpotlightState {
        SpotlightState {
            filling: Some(renaming()),
            ..SpotlightState::default()
        }
    }

    #[test]
    fn spotlight_asks_each_input_in_its_field_then_runs_the_act_with_every_value() {
        let mut spotlight = filling();
        let asked = |spotlight: &SpotlightState| spotlight.filling()?.asked().cloned();
        assert_eq!(
            asked(&spotlight).map(|(name, _)| name).as_deref(),
            Some("title")
        );
        spotlight.typed("Roadmap".into());
        assert_eq!(spotlight.take_value(), None);
        assert_eq!(spotlight.query, "");
        assert_eq!(
            asked(&spotlight).map(|(name, _)| name).as_deref(),
            Some("note")
        );
        spotlight.typed("clearer".into());
        let ran = spotlight.take_value();
        let values = match ran.map(|picked| picked.spot) {
            Some(Spot::Act(act)) => act.values,
            _ => Vec::new(),
        };
        assert_eq!(values, ["Roadmap", "clearer"]);
        assert_eq!(spotlight.filling(), None);
    }

    #[test]
    fn opening_spotlight_again_lets_a_half_filled_act_go() {
        let mut spotlight = filling();
        spotlight.typed("Roadmap".into());
        spotlight.take_value();
        spotlight.open_in(Mode::default());
        assert_eq!(spotlight.filling(), None);
    }

    #[test]
    fn an_acts_key_names_this_run_of_the_app_and_a_key_from_another_run_names_nothing() {
        let key = act_key(4, 9);
        assert_eq!(act_of_key(&key), Some((4, 9)));
        let boot = crate::runtime::acts::boot();
        let other = format!("act/{}/4/9", boot.wrapping_add(1));
        assert_eq!(act_of_key(&other), None);
        assert_eq!(act_of_key(&format!("{key}/1")), None);
        assert_eq!(act_of_key("help"), None);
    }
}
