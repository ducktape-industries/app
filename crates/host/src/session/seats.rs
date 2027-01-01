//! Every placed view pane's `Seat`, by the pane's layout `instance`: one
//! per view pane the shell's windows hold, placed where the shell says
//! (`place`: its window, and where it sits beyond it), told when it left
//! every window, and handed the session as
//! its props (`Session`, what is `Known` of its network, `Account`, this computer's `Halo` and the names `Rail` reads,
//! observed here; a seat turns only when they moved). It routes what a seat asks for:
//! a badge to `Rail`, a notice to `Notifications`, a slot view's trails to
//! `Trails`; what concerns the shell's windows (a title, a view seated, a
//! link, a float) is a `SeatsEvent`.
//! Which panes exist, and in which window, is the shell's
//! (the desktop's `shell::entities::DeskSeats` follows its desks). Each
//! program's notifier on its network (`runtime::notifier`) is handed the
//! same session and has what it asks routed as a pane's.
use super::rail::Opening;
use super::{
    Account, Halo, Known, KnownState, Notifications, Prefs, Rail, Screen, Session, SessionEvent,
    Slice, Trails,
};
use crate::backend::{LeadBy, WayThere};
use crate::runtime::notify::Entry;
use crate::runtime::{Intent, MayEnd, Network, Opener, Placed, Props, Seat, Settled, Turn};
use futures::StreamExt as _;
use futures::future::LocalBoxFuture;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, EventEmitter, Subscription, Task,
};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use view_wire::methods::Lead;

struct Routed {
    seat: Entity<Seat>,
    _heard: [Subscription; 2],
}

/// What a view whose pane closed may still ask for: that concerns the person, never the pane it had.
fn outlives_its_pane(intent: &Intent) -> bool {
    matches!(
        intent,
        Intent::Notified
            | Intent::OpenHeld(..)
            | Intent::Failed(_)
            | Intent::Chosen(_)
            | Intent::NetworkMark { .. }
            | Intent::NetworkWords { .. }
    )
}

/// Where the shell wants one pane's seat: its program, the window it is
/// drawn in with the body it is laid out in and whether that window is the
/// one in front (`None` while the window is not open yet), and where it
/// sits beyond its window.
pub type Place = (
    &'static str,
    Option<(AnyWindowHandle, Option<(f32, f32)>, bool)>,
    Placed,
);

/// What a seat asked for that the shell's windows answer.
#[derive(Clone, Debug)]
pub enum SeatsEvent {
    /// The view in the pane with this layout `instance` floats it
    /// (`host.float`): a window of its own, or only Keep on Top while it
    /// floats.
    Float(u64, view_wire::methods::Float),
    /// The view in the pane with this layout `instance` puts it back
    /// (`host.unfloat`).
    Unfloat(u64),
    /// The pane with this layout `instance` named its window.
    Title(u64, String),
    /// `program`'s view came: a window placed before it is widened to it.
    Seated(&'static str),
    /// What the pane with this layout `instance` was opened for stands whole.
    Came(u64),
    /// The pane with this layout `instance` says why no view is in it: none came, or the one there stopped.
    Stopped(u64),
    /// From the pane (`program`, `instance`): a link to open.
    OpenLink(&'static str, u64, String),
    OpenLinkFrom(&'static str, u64, String, u64),
    OpenWindow(&'static str, u64, String),
    OpenPane(&'static str, u64, String),
    OpenCard(&'static str, u64, String),
    OpenAside(&'static str, u64, String),
    /// From the pane (`program`, `instance`): one of the host's places to
    /// bring up (`host.show`).
    Show(&'static str, u64, view_wire::methods::Place),
    /// From the list `instance`, or a notifier: a notice of its network's, read by now, to open.
    OpenHeld(u64, Arc<Entry>, view_wire::methods::LinkPlace),
    Navigate(u64, view_wire::methods::Navigation),
    Left(u64, crate::history::Stood),
    Showing(u64, String),
    /// From the pane `instance`: the item its view named for the ask, or the asked route.
    Item(u64, u64, String),
    /// From the slot's view `instance`: close every pane of its network showing this item.
    CloseItem(u64, view_wire::methods::SlotItem),
    /// From the slot's view `instance`: a pane of this program to open for the numbered ask to make one thing.
    Create(u64, u64, &'static str),
    Turned(u64),
    /// What goes on in the pane `instance`, seen or not, is no longer what it was ([`Seat::goes_on`]).
    GoesOn(u64),
}

/// What leads any device to the network of the node at `url`, as its views are told it: none until this device heard.
fn lead_to(known: &KnownState, url: &str) -> Option<Lead> {
    match known.lead_to(url) {
        WayThere::Unheard => None,
        WayThere::Nothing => Some(Lead::Nothing),
        WayThere::By(lead) => Some(match lead.by {
            LeadBy::Link => Lead::Link(lead.to),
            LeadBy::Address => Lead::Address(lead.to),
        }),
    }
}

fn props_of(
    (session, known): (&Entity<Session>, &Entity<Known>),
    account: &Entity<Account>,
    rail: &Entity<Rail>,
    halo: &Entity<Halo>,
    cx: &App,
) -> Props {
    let session = session.read(cx).get();
    let held = account.read(cx);
    let account = held.get().account.as_ref();
    crate::runtime::props(
        session.connected,
        &session.chain,
        held.signer(),
        account.map(|holds| holds.as_ref().map(|(number, _)| *number)),
        &noded_client::endpoint::address_now(&session.connected_rpc),
    )
    .with_names(rail.read(cx).names().clone())
    .with_halo(halo.read(cx).get().door())
    .with_lead(lead_to(known.read(cx).get(), &session.connected_rpc))
}

pub struct Seats {
    map: BTreeMap<u64, Routed>,
    /// Seats whose pane closed while something asked of their view was under way, each until that is done
    /// ([`Settled`]).
    leaving: BTreeMap<u64, Routed>,
    session: Entity<Session>,
    known: Entity<Known>,
    account: Entity<Account>,
    rail: Entity<Rail>,
    halo: Entity<Halo>,
    notifications: Entity<Notifications>,
    trails: Entity<Trails>,
    prefs: Entity<Slice<Prefs>>,
    network: Arc<Network>,
    props: Props,
    key: Vec<u8>,
    _observing: Vec<Subscription>,
    _intents: Task<()>,
}

impl EventEmitter<SeatsEvent> for Seats {}

impl Seats {
    pub fn new(
        (session, known): (&Entity<Session>, &Entity<Known>),
        (account, screen): (&Entity<Account>, &Entity<Slice<Screen>>),
        halo: &Entity<Halo>,
        (rail, notifications, trails): (&Entity<Rail>, &Entity<Notifications>, &Entity<Trails>),
        prefs: &Entity<Slice<Prefs>>,
        network: Arc<Network>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut heard = network.intents();
        let _intents = cx.spawn(async move |this, cx| {
            while let Some((program, intent)) = heard.next().await {
                let routed = this.update(cx, |seats, cx| seats.notifier_said(program, intent, cx));
                if routed.is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            map: BTreeMap::new(),
            leaving: BTreeMap::new(),
            props: props_of((session, known), account, rail, halo, cx),
            key: Vec::new(),
            _intents,
            _observing: vec![
                cx.observe(session, |this, _, cx| this.props_moved(cx)),
                cx.observe(known, |this, _, cx| this.props_moved(cx)),
                cx.observe(account, |this, _, cx| this.props_moved(cx)),
                cx.observe(screen, |this, _, cx| this.props_moved(cx)),
                cx.observe(rail, |this, _, cx| this.props_moved(cx)),
                cx.observe(halo, |this, _, cx| this.props_moved(cx)),
                cx.observe_global::<MayEnd>(|this, cx| this.may_end(cx.global::<MayEnd>().0, cx)),
                cx.observe_global::<crate::locale::Languages>(|this, cx| this.key_moved(cx)),
            ],
            session: session.clone(),
            known: known.clone(),
            account: account.clone(),
            rail: rail.clone(),
            halo: halo.clone(),
            notifications: notifications.clone(),
            trails: trails.clone(),
            prefs: prefs.clone(),
            network,
        };
        this.key = this.encode_key(cx);
        this.network.set_key(this.key.clone());
        let reader_to_come = this.account.read(cx).reader_to_come(cx);
        this.network.set_reader_to_come(reader_to_come);
        this.network.set_props(this.props.clone());
        this
    }

    pub fn quit(&self, cx: &mut App) -> Vec<LocalBoxFuture<'static, ()>> {
        (self.map.values().chain(self.leaving.values()))
            .flat_map(|routed| routed.seat.update(cx, |seat, cx| seat.quit(cx)))
            .collect()
    }

    fn may_end(&self, may_end: bool, cx: &mut App) {
        for routed in self.map.values() {
            routed.seat.update(cx, |seat, cx| match may_end {
                true => seat.put_by(cx),
                false => seat.in_front_again(cx),
            });
        }
    }

    fn notifier_said(&mut self, program: &'static str, intent: Intent, cx: &mut Context<Self>) {
        self.route(program, crate::runtime::notifier::INSTANCE, intent, cx);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn props(&self) -> &Props {
        &self.props
    }

    fn encode_key(&self, cx: &App) -> Vec<u8> {
        crate::runtime::key_props(
            self.account.read(cx).key().as_ref(),
            ducktape_locale::Tongue::of(cx),
        )
    }

    fn key_moved(&mut self, cx: &mut Context<Self>) {
        let key = self.encode_key(cx);
        if key == self.key {
            return;
        }
        self.key = key;
        self.network.set_key(self.key.clone());
        for routed in self.map.values().chain(self.leaving.values()) {
            let key = self.key.clone();
            routed.seat.update(cx, |seat, cx| seat.set_key(key, cx));
        }
    }

    fn props_moved(&mut self, cx: &mut Context<Self>) {
        self.key_moved(cx);
        let reader_to_come = self.account.read(cx).reader_to_come(cx);
        self.network.set_reader_to_come(reader_to_come);
        let on = (&self.session, &self.known);
        let props = props_of(on, &self.account, &self.rail, &self.halo, cx);
        if props == self.props {
            return;
        }
        self.props = props;
        self.network.set_props(self.props.clone());
        for routed in self.map.values().chain(self.leaving.values()) {
            let props = self.props.clone();
            routed.seat.update(cx, |seat, cx| seat.set_props(props, cx));
        }
    }

    /// The seat of the pane with this layout `instance`.
    pub fn seat(&self, instance: u64) -> Option<Entity<Seat>> {
        self.map.get(&instance).map(|routed| routed.seat.clone())
    }

    /// A seat for every pane in `wanted`, placed where it says, and none
    /// for a pane no longer there ([`Seats::keep`]). Notifies when a seat
    /// came or went, never when one moved: a pane's view observes its own
    /// seat.
    pub fn place(&mut self, wanted: BTreeMap<u64, Place>, cx: &mut Context<Self>) {
        self.keep(|instance| wanted.contains_key(&instance), cx);
        let mut came = false;
        let opener = self.opener();
        for (instance, (program, window, placed)) in wanted {
            let props = &self.props;
            let key = &self.key;
            let network = &self.network;
            let routed = self.map.entry(instance).or_insert_with(|| {
                came = true;
                let seat = cx.new(|cx| Seat::at(network.clone(), program, instance, placed, cx));
                let intents = cx.subscribe(&seat, move |this, _, turn: &Turn, cx| {
                    let mut intents = turn.0.clone();
                    if this.leaving.contains_key(&instance) {
                        intents.retain(outlives_its_pane);
                    }
                    this.turned(program, instance, intents, cx)
                });
                let settles = cx.subscribe(&seat, move |this, seat, _: &Settled, cx| {
                    seat.read(cx).gives_its_view_back();
                    this.leaving.remove(&instance);
                });
                seat.update(cx, |seat, cx| {
                    seat.set_opener(opener.clone());
                    seat.set_key(key.clone(), cx);
                    seat.set_props(props.clone(), cx);
                });
                Routed {
                    seat,
                    _heard: [intents, settles],
                }
            });
            if let Some((window, body, in_front)) = window {
                routed.seat.update(cx, |seat, cx| {
                    seat.place(window, body, in_front, cx);
                    seat.set_placed(placed, cx);
                });
            }
        }
        if came {
            cx.notify();
        }
    }

    /// The seat of every other pane hidden, which routes the intents its
    /// last update produced, and let go once its view has done what a person
    /// asked of it ([`Seat::hide`]).
    pub fn keep(&mut self, kept: impl Fn(u64) -> bool, cx: &mut Context<Self>) {
        let gone: Vec<u64> = (self.map.keys().copied())
            .filter(|instance| !kept(*instance))
            .collect();
        if !gone.is_empty() {
            cx.notify();
        }
        let mut hidden = Vec::new();
        for instance in gone {
            let Some(routed) = self.map.remove(&instance) else {
                continue;
            };
            let program = routed.seat.read(cx).program();
            let intents = routed.seat.update(cx, |seat, cx| seat.hide(cx));
            let seat = routed.seat.read(cx);
            if seat.is_over() {
                seat.gives_its_view_back();
            } else {
                self.leaving.insert(instance, routed);
            }
            hidden.push((program, instance, intents));
        }
        for (program, instance, intents) in hidden {
            self.turned(program, instance, intents, cx);
            self.trails
                .update(cx, |trails, cx| trails.forget(instance, cx));
        }
    }

    fn opener(&self) -> Opener {
        let (rail, session) = (self.rail.downgrade(), self.session.downgrade());
        Rc::new(move |link: &str, cx: &App| {
            let chain = session.upgrade()?.read(cx).get().chain.clone();
            let opening = rail.upgrade()?.read(cx).framing(link, &chain);
            let Opening::Seat {
                program,
                route,
                notice: None,
            } = opening
            else {
                return None;
            };
            Some((program, route))
        })
    }

    fn turned(
        &mut self,
        program: &'static str,
        instance: u64,
        intents: Vec<Intent>,
        cx: &mut Context<Self>,
    ) {
        let placing = intents.iter().any(|intent| {
            matches!(
                intent,
                Intent::Title(_) | Intent::Showing(_) | Intent::Item(..)
            )
        });
        for intent in intents {
            self.route(program, instance, intent, cx);
        }
        if placing {
            cx.emit(SeatsEvent::Turned(instance));
        }
    }

    fn route(
        &mut self,
        program: &'static str,
        instance: u64,
        intent: Intent,
        cx: &mut Context<Self>,
    ) {
        match intent {
            Intent::NetworkMark {
                connection,
                picture,
            } => {
                self.session.update(cx, |session, cx| {
                    session.network_mark(connection, picture, cx)
                });
            }
            Intent::NetworkWords { connection, words } => {
                self.session.update(cx, |session, cx| {
                    session.network_words(connection, words, cx)
                });
            }
            Intent::Badge(count) => self
                .rail
                .update(cx, |rail, cx| rail.set_badge(program, count, cx)),
            Intent::Title(title) => cx.emit(SeatsEvent::Title(instance, title)),
            Intent::Haptic(haptic) => crate::haptics::play(haptic),
            Intent::Notified => self
                .notifications
                .update(cx, |notifications, cx| _ = notifications.refresh(cx)),
            Intent::Failed(why) => self
                .session
                .update(cx, |_, cx| cx.emit(SessionEvent::Failed(why))),
            Intent::Seated => cx.emit(SeatsEvent::Seated(program)),
            Intent::Came => cx.emit(SeatsEvent::Came(instance)),
            Intent::Stopped(_) => cx.emit(SeatsEvent::Stopped(instance)),
            Intent::OpenLink(link) => cx.emit(SeatsEvent::OpenLink(program, instance, link)),
            Intent::OpenLinkFrom(link, origin) => {
                cx.emit(SeatsEvent::OpenLinkFrom(program, instance, link, origin))
            }
            Intent::OpenWindow(link) => cx.emit(SeatsEvent::OpenWindow(program, instance, link)),
            Intent::OpenCard(link) => cx.emit(SeatsEvent::OpenCard(program, instance, link)),
            Intent::OpenPane(link) => cx.emit(SeatsEvent::OpenPane(program, instance, link)),
            Intent::OpenAside(link) => cx.emit(SeatsEvent::OpenAside(program, instance, link)),
            Intent::Show(place) => cx.emit(SeatsEvent::Show(program, instance, place)),
            Intent::OpenHeld(notice, place) => {
                cx.emit(SeatsEvent::OpenHeld(instance, notice, place))
            }
            Intent::Float(float) => cx.emit(SeatsEvent::Float(instance, float)),
            Intent::Unfloat => cx.emit(SeatsEvent::Unfloat(instance)),
            Intent::Navigate(step) => cx.emit(SeatsEvent::Navigate(instance, step)),
            Intent::Left(stood) => cx.emit(SeatsEvent::Left(instance, stood)),
            Intent::Showing(route) => cx.emit(SeatsEvent::Showing(instance, route)),
            Intent::Item(ask, item) => cx.emit(SeatsEvent::Item(instance, ask, item)),
            Intent::CloseItem(item) => cx.emit(SeatsEvent::CloseItem(instance, item)),
            Intent::Trails(rows) => self
                .trails
                .update(cx, |trails, cx| trails.set(instance, rows, cx)),
            Intent::Chosen(choices) => self
                .prefs
                .update(cx, |prefs, cx| prefs.take_choices(choices, cx)),
            Intent::Create(ask, made_by) => {
                let listed = (self.rail.read(cx).rows().iter())
                    .find(|row| row.program == made_by)
                    .map(|row| row.program);
                match listed {
                    Some(made_by) => cx.emit(SeatsEvent::Create(instance, ask, made_by)),
                    None => crate::runtime::create::end(ask),
                }
            }
            Intent::GoesOn => cx.emit(SeatsEvent::GoesOn(instance)),
            Intent::FrameAsk(..)
            | Intent::FrameAnswer(..)
            | Intent::LaidOut(_)
            | Intent::MeasureText(..)
            | Intent::Reveal(_) => {}
        }
    }

    #[cfg(feature = "door")]
    pub fn settle(&self, cx: &mut Context<Self>) -> Option<crate::ax::Landing> {
        let mut landing = None;
        for routed in self.map.values() {
            routed.seat.update(cx, |seat, cx| seat.turn(cx));
            landing = landing.or_else(|| routed.seat.update(cx, |seat, _| seat.landing()));
        }
        landing
    }

    /// Every seat the door no longer waits for: what is drawn of it may be behind.
    #[cfg(feature = "door")]
    pub fn working(&self, cx: &App) -> Vec<crate::ax::Working> {
        self.map
            .values()
            .map(|routed| routed.seat.read(cx))
            .filter(|seat| seat.still_working())
            .filter_map(|seat| Some((seat.window()?, seat.program())))
            .collect()
    }

    /// Every placed seat's view, for the inspector (`ax::inspect`): the
    /// window it is drawn in, its program and its tree.
    #[cfg(feature = "door")]
    pub fn seated(&self, cx: &App) -> Vec<crate::ax::inspect::Seated> {
        self.map
            .values()
            .filter_map(|routed| {
                let seat = routed.seat.read(cx);
                Some((seat.window()?, seat.program(), seat.tree()?))
            })
            .collect()
    }

    #[cfg(feature = "door")]
    pub fn stopped(&self, cx: &App) -> Vec<crate::ax::Stopped> {
        self.map
            .values()
            .filter_map(|routed| {
                let seat = routed.seat.read(cx);
                let words = seat
                    .standin()?
                    .words
                    .said(ducktape_locale::Tongue::of(cx))
                    .to_string();
                Some((seat.window()?, seat.program(), words))
            })
            .collect()
    }
}
