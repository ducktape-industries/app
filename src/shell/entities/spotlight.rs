//! ⌘K, one for the whole app: what is typed, the picked row, and what the text finds, held apart by
//! who found it, each network and then the app itself: in which order it is listed is for the view
//! that lays it out to say (`spotlight_view.rs`). In Ask, whom the typed text can be sent to, for
//! that same view, and where it stands once it is sent.
use super::overlays::{ActSpot, SettingsPage};
use super::{Picked, RowNetwork, Slice, Spot, SpotRow};
use crate::backend::SpotlightRecent;
use crate::runtime::acts::Offered;
use crate::runtime::{RailRow, Ships};
use crate::shell::screens;
use crate::shell::shortcuts::{Does, Toward};
use crate::ui::layout::{Layout, Side};
use ::words::Fit;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::runtime::pages;
use ducktape_host::session::NetworkAction;
use gpui_kit::Context;
use std::rc::Rc;
use view_wire::methods::{Findable, SlotAskee, SlotEnd, SlotFound, SlotFoundRow};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpotlightState {
    pub(crate) query: String,
    /// The row of the list picked, by its number; none for the first.
    pub(crate) pick: Option<u64>,
    pub(crate) mode: Mode,
    /// The person is picking whom to ask.
    pub(crate) choosing: bool,
    pub(crate) asking: Asking,
    pub(crate) ask_picked: Option<(String, u64)>,
    pub(crate) filling: Option<Picked>,
}

/// What Spotlight's one field does: find a row to run, or ask an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Find a row to run.
    #[default]
    Search,
    /// Send the text to an agent, as a question of its own.
    Ask,
}

/// Where an ask of the text in the field stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Asking {
    /// Nothing sent for this text.
    #[default]
    Typing,
    /// Sent under `key`, its answer not back yet.
    Sending { key: String },
    /// Refused or never sent: nothing opened, the text stays.
    Refused(String),
    /// Sent and its answer went missing: sending again reuses its key.
    Unknown { key: String },
}

/// What Spotlight holds.
pub(crate) struct Spotlight {
    state: Slice<SpotlightState>,
}

impl Default for Spotlight {
    fn default() -> Self {
        Self {
            state: Slice::new(SpotlightState::default()),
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
    /// The field says `query` after an edit. One that leaves its words as they were, as the end of a
    /// composition does, is no typing.
    pub(crate) fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        let _timed = crate::perf::time(crate::perf::Key::Shell, "reducer.overlay");
        self.edit(
            |spotlight| {
                if spotlight.query != query {
                    spotlight.typed(query);
                }
            },
            cx,
        );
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

    /// Shows whom the person can ask, from the one the question goes to now, or puts them away.
    pub(crate) fn choose(&mut self, choosing: bool, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.chooses(choosing), cx);
    }

    pub(crate) fn chose_agent(&mut self, chain: String, agent: u64, cx: &mut Context<Self>) {
        self.edit(
            |spotlight| {
                spotlight.ask_picked = Some((chain, agent));
                spotlight.chooses(false);
            },
            cx,
        );
    }

    pub(crate) fn sending(&mut self, key: String, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.asking = Asking::Sending { key }, cx);
    }

    pub(crate) fn landed(&mut self, key: &str, end: &SlotEnd, cx: &mut Context<Self>) {
        self.edit(|spotlight| spotlight.land(key, end), cx);
    }

    pub(crate) fn pick(&mut self, row: Option<u64>, cx: &mut Context<Self>) {
        let _timed = crate::perf::time(crate::perf::Key::Shell, "reducer.overlay");
        self.edit(|spotlight| spotlight.pick = row, cx);
    }
}

const PROGRAM: Phrase = crate::sentences::program;
const NETWORK: Phrase = crate::sentences::network;
const COMMAND: Phrase = crate::sentences::command;
const NOT_CONNECTED: Phrase = crate::sentences::not_connected_in_text;
const SETTINGS: Phrase = crate::sentences::settings;
const AGENT: Phrase = crate::sentences::agent;

/// A network Spotlight lists, in the order Settings › Networks lists them: its name, the node a
/// pick of it reaches, and what it offers once the app holds it connected.
pub(crate) struct SpotNetwork<'a> {
    pub(crate) label: String,
    pub(crate) host: String,
    pub(crate) node: String,
    pub(crate) reached: Option<Reached<'a>>,
}

/// A network the app holds: its chain, whether its node answers now, its rail, what its views offer
/// Search, what its finder found for the text typed, what its account can do, and the programs its own
/// windows hold.
pub(crate) struct Reached<'a> {
    pub(crate) chain: String,
    pub(crate) connected: bool,
    pub(crate) rail: &'a [RailRow],
    pub(crate) findable: Vec<Findable>,
    pub(crate) found: Option<SlotFound>,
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

fn owner_of(rail: &[RailRow], link: &str) -> Phrase {
    let Ok(link) = ducklink::Link::parse(link) else {
        return Phrase::default();
    };
    screens::program_name(rail, &link.program)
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
    networks: Vec<Theirs>,
    own: Vec<SpotRow>,
}

/// What one network offers: its own rows, and what its finder told last, where one listens there.
struct Theirs {
    network: RowNetwork,
    rows: Vec<SpotRow>,
    told: Option<Told>,
}

/// What a network's finder told last: the text it found it for, whether more may come, what is called
/// that, and what says it, under the name of the program each is in.
struct Told {
    text: String,
    searching: bool,
    missed: bool,
    named: Vec<SpotRow>,
    says: Vec<Section>,
}

impl Told {
    fn of(found: SlotFound, rail: &[RailRow], network: &RowNetwork) -> Self {
        let mut told = Self {
            text: found.text,
            searching: found.searching,
            missed: found.missed,
            named: Vec::new(),
            says: Vec::new(),
        };
        for found in found.rows {
            let SlotFoundRow {
                title,
                meta,
                link,
                program,
                by_name,
            } = found;
            let label = screens::program_name(rail, &program);
            let row = SpotRow {
                kind: label.clone(),
                title: Words::as_is(title),
                also: Words::default(),
                meta: Words::as_is(meta),
                spot: Spot::Link(link),
                held: false,
                network: Some(network.clone()),
            };
            if by_name {
                told.named.push(row);
                continue;
            }
            let title = Some(label);
            match told.says.iter_mut().find(|section| section.title == title) {
                Some(section) => section.rows.push(row),
                None => told.says.push(Section {
                    title,
                    rows: vec![row],
                }),
            }
        }
        told
    }
}

impl OnOffer {
    /// Every row, the networks' before the app's own.
    #[cfg(test)]
    pub(crate) fn rows(self) -> impl Iterator<Item = SpotRow> {
        let theirs = self.networks.into_iter().flat_map(|theirs| theirs.rows);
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

/// What the window lists under its field, for the view that lays Spotlight out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ForTheView {
    Found(Rc<Found>),
    Ask(Rc<Askable>),
}

/// What a list is for: a text typed to search for, or whom to ask, the person picking one or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ListFor {
    Text(String),
    Ask { choosing: bool },
}

impl ForTheView {
    pub(crate) fn of(&self) -> ListFor {
        match self {
            Self::Found(found) => ListFor::Text(found.text.clone()),
            Self::Ask(ask) => ListFor::Ask {
                choosing: ask.choosing,
            },
        }
    }

    pub(crate) fn asks(&self) -> bool {
        matches!(self, Self::Ask(_))
    }

    /// It holds no row that was found for its text.
    pub(crate) fn finds_nothing(&self) -> bool {
        match self {
            Self::Found(found) => found.sources.iter().all(Source::finds_nothing),
            Self::Ask(_) => false,
        }
    }
}

/// Whom the person can ask, network by network, and where what they asked stands. What they type is
/// not in it: the view that lays this out is never told that.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Askable {
    pub(crate) networks: Vec<AskableOn>,
    pub(crate) to: Option<Picked>,
    pub(crate) choosing: bool,
    pub(crate) stands: Asking,
}

/// The agents of one network that answer the person: none until it says, or why they could not be read.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AskableOn {
    pub(crate) network: String,
    pub(crate) agents: Option<Result<Vec<SpotRow>, String>>,
}

/// What one of them found: a network, or the app itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    /// It is the network of the window in front.
    pub(crate) in_front: bool,
    pub(crate) searching: bool,
    pub(crate) earlier: bool,
    pub(crate) unsettled: bool,
    /// Not all of it was looked through, or none of it: nobody there finds, or its node is not reached.
    pub(crate) missed: bool,
    pub(crate) sections: Vec<Section>,
}

impl Source {
    /// What says an earlier text stands under a title until the network answers for this one; a row
    /// with no title fits this one by its name.
    fn finds_nothing(&self) -> bool {
        let found = |section: &Section| section.title.is_none() | !self.earlier;
        !(self.sections.iter()).any(|section| found(section) & !section.rows.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub(crate) title: Option<Phrase>,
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
        also: Words::default(),
        meta,
        spot,
        held: false,
        network,
    };
    let also = |name: &Phrase| {
        name.translated(t)
            .map(|_| name.english())
            .unwrap_or_default()
    };
    let held = networks
        .iter()
        .filter_map(|network| network.reached.as_ref());
    let reached: Vec<(RowNetwork, &Reached<'_>)> =
        row_networks(networks).into_iter().zip(held).collect();
    let mut offered = Vec::with_capacity(reached.len());
    for (named, reached) in &reached {
        let mut rows = Vec::new();
        let views = || {
            (reached.rail.iter())
                .filter(|listed| listed.ships == Ships::View)
                .filter(|listed| listed.door != crate::runtime::Door::LinksOnly)
        };
        rows.extend(views().map(|listed| SpotRow {
            kind: PROGRAM,
            title: listed.label.said(t),
            also: also(&listed.label),
            meta: (listed.group.as_ref()).map_or_else(Words::default, |group| group.said(t)),
            spot: Spot::Open(listed.program),
            held: reached.held.contains(&listed.program),
            network: Some(named.clone()),
        }));
        let places = |listed: &RailRow| {
            let (chain, program) = (reached.chain.clone(), listed.program);
            let (kind, on) = (listed.label.clone(), named.clone());
            (listed.places.clone().into_iter()).filter_map(move |place| {
                let tail: Vec<&str> = place.route.split('/').collect();
                let link = ducklink::mint(&chain, program, &tail)?;
                let (title, spot) = (place.name.said(t), Spot::Link(link));
                let meta = Words::default();
                Some(SpotRow {
                    also: also(&place.name),
                    ..row(kind.clone(), title, meta, spot, Some(on.clone()))
                })
            })
        };
        rows.extend(views().flat_map(places));
        rows.extend(reached.findable.iter().cloned().map(|item| {
            let owner = owner_of(reached.rail, &item.link);
            let spot = Spot::Link(item.link);
            row(
                owner,
                Words::as_is(item.title),
                Words::default(),
                spot,
                Some(named.clone()),
            )
        }));
        rows.extend(reached.acts.iter().cloned().map(|offered| {
            let owner = screens::program_name(reached.rail, offered.program);
            let act = offered.offer;
            let title = format!("{} · {}", act.name, act.target);
            let inputs = (act.inputs.into_iter())
                .map(|input| (input.name, input.about))
                .collect();
            let spot = Spot::Act(ActSpot {
                chain: offered.chain,
                instance: offered.instance,
                key: act.key,
                name: act.name,
                title: title.clone(),
                inputs,
                values: Vec::new(),
            });
            row(
                owner,
                Words::as_is(title),
                Words::as_is(act.place),
                spot,
                Some(named.clone()),
            )
        }));
        let told = reached.found.clone();
        offered.push(Theirs {
            network: named.clone(),
            rows,
            told: told.map(|found| Told::of(found, reached.rail, named)),
        });
    }
    let mut rows = Vec::new();
    for network in networks {
        let meta = match network.reached {
            Some(_) => Words::as_is(network.host.clone()),
            None => NOT_CONNECTED.said(t),
        };
        let spot = Spot::Network(NetworkAction::Switch(network.node.clone()));
        rows.push(row(
            NETWORK,
            Words::as_is(network.label.clone()),
            meta,
            spot,
            None,
        ));
    }
    rows.push(row(
        COMMAND,
        say!(t, help),
        say!(t, keys_and_desk),
        Spot::Help,
        None,
    ));
    rows.push(row(
        COMMAND,
        say!(t, ducktape_settings),
        say!(t, theme_networks),
        Spot::Settings,
        None,
    ));
    rows.extend(SettingsPage::every().map(|page| {
        let (name, beside) = (page.name().said(t), page.beside().said(t));
        row(SETTINGS, name, beside, Spot::Page(page), None)
    }));
    if headless {
        rows.push(row(
            COMMAND,
            say!(t, notifications),
            say!(t, needs_you_unread),
            Spot::Notifications,
            None,
        ));
    }
    for (named, reached) in &reached {
        if headless {
            let spot = Spot::Account;
            rows.push(row(
                COMMAND,
                say!(t, account),
                Words::default(),
                spot,
                Some(named.clone()),
            ));
        }
        if reached.without_an_account {
            let spot = Spot::CreateAccount;
            let title = say!(t, create_account);
            rows.push(row(
                COMMAND,
                title,
                Words::default(),
                spot,
                Some(named.clone()),
            ));
        }
        let has_an_account = reached.keyed & !reached.without_an_account;
        if has_an_account {
            rows.push(row(
                COMMAND,
                pages::RECOVERY_WORDS.name.said(t),
                pages::RECOVERY_WORDS.beside.said(t),
                Spot::RecoveryWords,
                Some(named.clone()),
            ));
        }
    }
    if reached.iter().any(|(_, reached)| reached.keyed) {
        rows.push(row(
            COMMAND,
            say!(t, lock),
            say!(t, this_devices_key_in_text),
            Spot::Lock,
            None,
        ));
    }
    if let Some(Arranges { alone }) = desk {
        let alone = alone.map(|alone| {
            let title = match alone {
                false => say!(t, show_only_this_window),
                true => say!(t, show_split_again),
            };
            let meta = say!(t, this_desk);
            (title, meta, Spot::Alone(alone))
        });
        let sides = Side::EVERY.map(|side| {
            let meta = say!(t, split_this_desk);
            let carried = Does::To(Toward::Carry, side).name();
            (carried.said(t), meta, Spot::Side(side))
        });
        for (title, meta, spot) in alone.into_iter().chain(sides) {
            rows.push(row(COMMAND, title, meta, spot, None));
        }
    }
    if let Some((key, on)) = on_top {
        let state = match on {
            true => say!(t, on_in_text),
            false => say!(t, off_in_text),
        };
        rows.push(row(
            COMMAND,
            say!(t, keep_on_top),
            say!(t, this_window_state, state),
            Spot::KeepOnTop(key),
            None,
        ));
    }
    for (title, mode) in [
        (say!(t, light_appearance), crate::backend::Appearance::Light),
        (say!(t, dark_appearance), crate::backend::Appearance::Dark),
        (
            say!(t, match_systems_appearance),
            crate::backend::Appearance::System,
        ),
    ] {
        let spot = Spot::Appearance(mode);
        rows.push(row(COMMAND, title, Words::default(), spot, None));
    }
    for action in ducktape_host::session::switcher_tail() {
        let title = match action {
            NetworkAction::Manage => say!(t, manage_networks),
            _ => say!(t, add_network_dots),
        };
        let spot = Spot::Network(action);
        rows.push(row(COMMAND, title, Words::default(), spot, None));
    }
    OnOffer {
        networks: offered,
        own: rows,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn best_first(query: &str, offered: OnOffer) -> Vec<SpotRow> {
    let folded = ::words::fold(query.trim());
    let OnOffer { networks, own } = offered;
    let theirs = networks.into_iter().flat_map(|mut theirs| {
        theirs.rows.retain(|row| fits(&folded, row));
        let named = theirs.told.into_iter().flat_map(|told| told.named);
        add_unlisted(&mut theirs.rows, named);
        theirs.rows
    });
    let own = own.into_iter().filter(|row| fits(&folded, row));
    let mut rows: Vec<SpotRow> = theirs.chain(own).collect();
    if !folded.is_empty() {
        rows.sort_by_key(|row| std::cmp::Reverse(fit(&folded, row)));
    }
    rows
}

fn opens(rows: &[SpotRow], spot: &Spot) -> bool {
    rows.iter().any(|row| row.spot == *spot)
}

fn add_unlisted(rows: &mut Vec<SpotRow>, named: impl IntoIterator<Item = SpotRow>) {
    for row in named {
        if !opens(rows, &row.spot) {
            rows.push(row);
        }
    }
    rows.sort_by_key(|row| matches!(row.spot, Spot::Act(_)));
}

/// Whether a row fits what was typed, folded; every row fits nothing typed.
fn fits(folded: &str, row: &SpotRow) -> bool {
    folded.is_empty() || fit(folded, row).is_some()
}

fn fit(folded: &str, row: &SpotRow) -> Option<Fit> {
    Fit::of(folded, &row.title, &row.meta).max(Fit::of(folded, &row.also, ""))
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

    pub(crate) fn found(&self, offered: OnOffer, chain_in_front: &str) -> Found {
        let text = self.query.trim();
        let folded = ::words::fold(text);
        let looks = !self.looks_for().is_empty();
        let OnOffer { networks, mut own } = offered;
        own.retain(|row| fits(&folded, row));
        let theirs = networks.into_iter().map(|theirs| {
            let Theirs {
                network,
                mut rows,
                told,
            } = theirs;
            rows.retain(|row| fits(&folded, row));
            let mut source = Source {
                in_front: network.chain == chain_in_front,
                searching: false,
                earlier: false,
                unsettled: false,
                missed: looks,
                sections: Vec::new(),
            };
            let mut says = Vec::new();
            if let Some(mut told) = told.filter(|_| looks) {
                let is_current = told.text == text;
                (told.named).retain(|row| is_current | fits(&folded, row));
                let found_nothing = told.named.is_empty() & told.says.is_empty();
                source.earlier = !is_current & !told.text.is_empty();
                source.searching = match is_current {
                    true => told.searching & found_nothing,
                    false => told.text.is_empty(),
                };
                source.unsettled = !is_current | told.searching;
                source.missed = told.missed;
                add_unlisted(&mut rows, told.named);
                says = told.says;
                for section in &mut says {
                    section.rows.retain(|row| !opens(&rows, &row.spot));
                }
            }
            source.sections = vec![Section { title: None, rows }];
            source.sections.append(&mut says);
            source
        });
        let own = Source {
            in_front: false,
            searching: false,
            earlier: false,
            unsettled: false,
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

    pub(crate) fn looks_for(&self) -> &str {
        match self.mode {
            Mode::Search if self.filling.is_none() => self.query.trim(),
            _ => "",
        }
    }

    fn typed(&mut self, query: String) {
        self.query = query;
        self.chooses(false);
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
        self.choosing = false;
    }

    fn chooses(&mut self, choosing: bool) {
        self.choosing = choosing;
        self.pick = None;
    }

    /// The list the field asks for as it stands.
    pub(crate) fn list_for(&self) -> ListFor {
        match self.mode {
            Mode::Search => ListFor::Text(self.query.trim().to_owned()),
            Mode::Ask => ListFor::Ask {
                choosing: self.choosing,
            },
        }
    }

    /// The key the next send goes under: the one whose answer went missing, so a second send of it is
    /// the same question.
    pub(crate) fn key(&self) -> Option<String> {
        match &self.asking {
            Asking::Unknown { key, .. } => Some(key.clone()),
            _ => None,
        }
    }

    fn land(&mut self, key: &str, end: &SlotEnd) {
        let ours = matches!(&self.asking, Asking::Sending { key: sent } if sent == key);
        if !ours {
            return;
        }
        self.asking = match end {
            SlotEnd::Done { .. } => Asking::Typing,
            SlotEnd::Refused(why) => Asking::Refused(why.clone()),
            SlotEnd::InDoubt => Asking::Unknown {
                key: key.to_owned(),
            },
        };
    }
}

/// The key Spotlight's recent list keeps an ask under, with the chain asked on.
pub(crate) const ASK: &str = "ask";

/// A network Ask can send to: its chain and name, whether its node answers now, the agents
/// its notifier says the person can ask there (none until it says, or why they could not be
/// read), and the one picked on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskNetwork {
    pub(crate) chain: String,
    pub(crate) label: String,
    pub(crate) connected: bool,
    pub(crate) agents: Option<Result<Vec<SlotAskee>, String>>,
    pub(crate) picked: Option<u64>,
}

impl AskNetwork {
    /// The agent an ask here goes to: the one picked while it is still listed, else the
    /// first listed.
    pub(crate) fn chosen(&self) -> Option<u64> {
        let Some(Ok(agents)) = &self.agents else {
            return None;
        };
        let listed = |agent: &u64| agents.iter().any(|askee| askee.account == *agent);
        self.picked
            .filter(listed)
            .or_else(|| agents.first().map(|askee| askee.account))
    }
}

/// What Ask draws: every network it can send to, and the one its chip names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskDrawn {
    pub(crate) networks: Vec<AskNetwork>,
    pub(crate) at: usize,
}

impl AskDrawn {
    /// The chip's network: the one of the agent picked, else the one asked on last, else the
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

    /// The agent an ask goes to now: the chip network's chosen one.
    pub(crate) fn agent(&self) -> Option<(String, u64)> {
        let network = self.network();
        Some((network.chain.clone(), network.chosen()?))
    }

    /// The chip's words: the agent and its network, or what is missing.
    pub(crate) fn chip(&self, t: Tongue) -> Words {
        let network = self.network();
        let Some(chosen) = network.chosen() else {
            return say!(t, choose_agent);
        };
        let named = (network.agents.as_ref())
            .and_then(|read| read.as_ref().ok())
            .and_then(|agents| agents.iter().find(|agent| agent.account == chosen))
            .map(|agent| Words::as_is(agent.name.clone()))
            .unwrap_or_else(|| say!(t, account_chosen, chosen));
        Words::as_is(format!("{named} \u{b7} {}", network.label))
    }

    /// What the view that lays Ask out is given: each network's agents as rows, in its own order.
    pub(crate) fn listed(&self, spotlight: &SpotlightState, t: Tongue) -> Askable {
        let to = self.agent().map(|(chain, agent)| Picked {
            chain: Some(chain),
            spot: Spot::Agent(agent),
        });
        let row = |network: &AskNetwork, agent: &SlotAskee| {
            let mut row = SpotRow {
                kind: AGENT,
                title: Words::as_is(agent.name.clone()),
                also: Words::default(),
                meta: Words::default(),
                spot: Spot::Agent(agent.account),
                held: false,
                network: Some(RowNetwork {
                    chain: network.chain.clone(),
                    label: network.label.clone(),
                    connected: network.connected,
                }),
            };
            if to.as_ref() == Some(&row.picked()) {
                row.meta = say!(t, ask_sends_here);
            }
            row
        };
        let networks = self.networks.iter().map(|network| AskableOn {
            network: network.label.clone(),
            agents: (network.agents.as_ref()).map(|read| match read {
                Ok(agents) => Ok(agents.iter().map(|agent| row(network, agent)).collect()),
                Err(why) => Err(why.clone()),
            }),
        });
        Askable {
            networks: networks.collect(),
            choosing: spotlight.choosing,
            stands: spotlight.asking.clone(),
            to,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{Place, Prep, shown_for_test};

    fn row(title: &str, meta: &str, spot: Spot) -> SpotRow {
        SpotRow {
            kind: COMMAND,
            title: Words::as_is(title.to_owned()),
            also: Words::default(),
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
            label: Phrase::as_is(label.to_owned()),
            icon: String::new(),
            tint: Default::default(),
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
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
            found: None,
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
        let offered = listed(&networks, Tongue::ENGLISH, false, None, None);
        let rows: Vec<SpotRow> = offered.rows().collect();
        let programs: Vec<_> = (rows.iter())
            .filter(|row| row.kind == PROGRAM)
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
            .filter(|row| row.kind == NETWORK)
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
            .filter(|row| row.kind == COMMAND)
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
            [
                ("Make recovery words", Some("duckpond")),
                ("Create account", Some("acme"))
            ],
            "only acme's key holds no account on its network"
        );
        assert_eq!(count("Account"), 0, "the console's own menu holds it");
        assert_eq!(
            count("Show only this window") + count("Move this window right") + count("Keep on top"),
            0,
            "no window in front"
        );
    }

    #[test]
    fn an_app_that_only_reads_finds_no_networks_to_add_or_manage() {
        let found = || {
            let offered = listed(&[], Tongue::ENGLISH, false, None, None);
            let titles: Vec<String> = offered.rows().map(|row| row.title.to_string()).collect();
            [
                "Workspaces",
                "Add a workspace…",
                "Manage workspaces…",
                "Help",
            ]
            .map(|title| titles.iter().any(|listed| listed == title))
        };
        assert_eq!(found(), [true; 4]);
        ducktape_host::contract::testing::reads_only_for_test(true);
        assert_eq!(found(), [false, false, false, true]);
        ducktape_host::contract::testing::reads_only_for_test(false);
    }

    #[test]
    fn with_no_network_connected_only_the_networks_and_the_apps_commands_are_listed() {
        let networks = [SpotNetwork {
            label: "duckpond".into(),
            host: "duckpond.example".into(),
            node: "https://duckpond.example".into(),
            reached: None,
        }];
        let offered = listed(&networks, Tongue::ENGLISH, true, None, None);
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
        assert_eq!(owner_of(&rail, &task), Phrase::as_is("Tasks"));
        assert_eq!(owner_of(&rail, &page), Phrase::as_is("Pages"));
        assert_eq!(owner_of(&rail, "not a link"), Phrase::default());
    }

    #[test]
    fn a_view_and_a_place_in_it_are_listed_as_the_reader_reads_them_and_found_by_the_english_too() {
        let rail = [
            RailRow {
                label: shown_for_test("Files", "파일"),
                group: Some(shown_for_test("More", "기타")),
                places: vec![Place {
                    route: "shared".into(),
                    icon: String::new(),
                    name: shown_for_test("Shared", "공유"),
                }],
                ..rail_row("files", "", Ships::View)
            },
            rail_row("forge", "Forge", Ships::View),
        ];
        let chain = ducklink::ChainId::of("duckpond", &[0; 32]).unwrap();
        let networks = [SpotNetwork {
            label: "duckpond".into(),
            host: "duckpond.example".into(),
            node: "https://duckpond.example".into(),
            reached: Some(Reached {
                chain: chain.to_string(),
                connected: true,
                rail: &rail,
                findable: Vec::new(),
                found: None,
                acts: Vec::new(),
                keyed: false,
                without_an_account: false,
                held: Vec::new(),
            }),
        }];
        let korean = Tongue::brought("ko");
        let finds = |typed: &str, t: Tongue| -> Vec<String> {
            let folded = ::words::fold(typed);
            (listed(&networks, t, false, None, None).rows())
                .filter(|row| !matches!(row.spot, Spot::Network(_)) && row.network.is_some())
                .filter(|row| fits(&folded, row))
                .map(|row| format!("{} {} {}", row.kind.said(t), row.title, row.meta))
                .collect()
        };
        let program = PROGRAM.said(korean);
        assert_eq!(finds("파일", korean), [format!("{program} 파일 기타")]);
        assert_eq!(finds("files", korean), [format!("{program} 파일 기타")]);
        assert_eq!(finds("shared", korean), ["파일 공유 "]);
        assert_eq!(finds("files", Tongue::ENGLISH), ["Program Files More"]);
        assert!(finds("파일", Tongue::ENGLISH).is_empty());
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
            row("Ducktape settings", "theme, workspaces", link("d")),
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
            Theirs {
                network: row.network.clone().expect("its network"),
                rows: vec![row],
                told: None,
            }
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

    fn agent(number: u64, name: &str) -> SlotAskee {
        SlotAskee {
            account: number,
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
        assert_eq!(drawn.chip(Tongue::ENGLISH), "ops \u{b7} b net");
        assert_eq!(drawn.agent(), Some(("b".into(), 5)));
        let drawn = AskDrawn::of(two(), None, &SpotlightRecent::default()).unwrap();
        assert_eq!(drawn.at, 0);
        assert_eq!(drawn.chip(Tongue::ENGLISH), "tech \u{b7} a net");
        assert_eq!(drawn.agent(), Some(("a".into(), 21)));
    }

    #[test]
    fn the_network_of_the_agent_picked_wins_and_a_gone_one_falls_back() {
        let drawn = AskDrawn::of(two(), Some("a"), &asked_on(&["b"])).unwrap();
        assert_eq!(drawn.at, 0);
        let drawn = AskDrawn::of(two(), Some("gone"), &asked_on(&["gone", "b"])).unwrap();
        assert_eq!(drawn.at, 1);
        assert_eq!(AskDrawn::of(Vec::new(), None, &asked_on(&["a"])), None);
    }

    #[test]
    fn every_networks_agents_are_listed_and_only_the_one_asked_says_so() {
        let mut networks = two();
        networks.push(AskNetwork {
            agents: None,
            ..network("c", &[], None)
        });
        let drawn = AskDrawn::of(networks, None, &SpotlightRecent::default()).unwrap();
        let listed = drawn.listed(&SpotlightState::default(), Tongue::ENGLISH);
        let said = |on: &AskableOn| -> Vec<(Spot, String)> {
            let rows = (on.agents.iter()).flat_map(|read| read.as_ref().expect("read"));
            rows.map(|row| (row.spot.clone(), row.meta.to_string()))
                .collect()
        };
        let said: Vec<_> = listed.networks.iter().map(said).collect();
        let (tech, chief, ops) = (Spot::Agent(21), Spot::Agent(17), Spot::Agent(5));
        assert_eq!(
            said,
            [
                vec![
                    (tech.clone(), "Ask sends here".into()),
                    (chief, String::new())
                ],
                vec![(ops, String::new())],
                Vec::new()
            ]
        );
        let to = listed.to.expect("whom it goes to");
        assert_eq!((to.chain.as_deref(), to.spot), (Some("a"), tech));
    }

    #[test]
    fn a_picked_agent_no_longer_listed_falls_to_the_first() {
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
            asking: Asking::Sending { key: "m1".into() },
            ..SpotlightState::default()
        };
        state.land(
            "m0",
            &SlotEnd::Done {
                link: String::new(),
                place: String::new(),
            },
        );
        assert!(matches!(state.asking, Asking::Sending { .. }));
        state.land("m1", &SlotEnd::InDoubt);
        assert_eq!(state.key(), Some("m1".into()));
        state.typed("edited".into());
        assert_eq!(state.asking, Asking::Typing);
        assert_eq!(state.key(), None);
    }

    #[test]
    fn a_refusal_keeps_the_text_and_typing_clears_it() {
        let mut state = SpotlightState {
            query: "why".into(),
            asking: Asking::Sending { key: "m1".into() },
            ..SpotlightState::default()
        };
        state.land("m1", &SlotEnd::Refused("not an agent".into()));
        assert_eq!(state.asking, Asking::Refused("not an agent".into()));
        assert_eq!(state.query, "why");
        state.typed("why?".into());
        assert_eq!(state.asking, Asking::Typing);
    }

    #[test]
    fn tab_flips_the_mode_and_puts_the_agents_away_and_opening_clears_the_text() {
        let mut state = SpotlightState {
            query: "old".into(),
            choosing: true,
            ..SpotlightState::default()
        };
        state.turned_to(Mode::Ask);
        assert_eq!((state.mode, state.choosing), (Mode::Ask, false));
        state.turned_to(Mode::Search);
        assert_eq!(state.mode, Mode::Search);
        state.open_in(Mode::Ask);
        assert_eq!((state.mode, state.query.as_str()), (Mode::Ask, ""));
    }
}

#[cfg(test)]
mod found_tests;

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
                name: "Rename".into(),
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
