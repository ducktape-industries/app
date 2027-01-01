//! The desktop's half of the seats: which view panes exist, and in which
//! window, is the windows' desks' to say. `DeskSeats` follows `Windows`,
//! every window's `Desk` and the Nets `Nets` holds, tells the shared `Seats` where each pane's
//! seat is placed (`Seats::place`: its window, floated by its view or
//! not, kept on top or not; hidden while its network is covered in that
//! window by another), and answers what a seat asks of the
//! windows (`SeatsEvent`): a title to the desk holding its pane, a view
//! seated to the desks holding it, a link or a float to `Windows`. What a
//! covered network's view asks to have opened is not opened: nothing of its
//! comes over the network in front. What the view under a window's bell opens closes the bell.
//! It tells each view of the program that stays over every screen whether it is the one that does.
//! An empty tab is the seat of the page the network's sidebar names for one (`Rail::empty_tab`): that
//! view hears what the sidebar does, in no window's slot, and the pane stays empty to its desk.
use super::slot_feed::bell_is_open;
use super::windows::Seating;
use super::{Desk, Hosted, Nets, Overlay, Seats, Windows};
use crate::runtime::{ItemAsked, Placed, create, slot};
use crate::shell::WindowKind;
use crate::shell::layers::view_body;
use crate::ui::layout::{Layout, Pane};
use ducktape_host::session::slot_feed::{Named, opening};
use ducktape_host::session::{Place, SeatsEvent};
use gpui_kit::{App, Context, Entity, EntityId, Subscription, WeakEntity, px, size};
use std::collections::{BTreeMap, HashMap};
use view_wire::methods::{FrameLayout, Navigation, OverAll};

pub(crate) struct DeskSeats {
    windows: WeakEntity<Windows>,
    nets: Entity<Nets>,
    followed: HashMap<EntityId, Subscription>,
    slotted: BTreeMap<(&'static str, u64), (String, slot::Seated)>,
    asked: BTreeMap<u64, u64>,
    turning: BTreeMap<u64, Named>,
    heard: Vec<(Entity<Seats>, Subscription)>,
    _observing: [Subscription; 2],
}

impl DeskSeats {
    pub(crate) fn new(
        windows: &Entity<Windows>,
        nets: &Entity<Nets>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            windows: windows.downgrade(),
            nets: nets.clone(),
            followed: HashMap::new(),
            slotted: BTreeMap::new(),
            asked: BTreeMap::new(),
            turning: BTreeMap::new(),
            heard: Vec::new(),
            _observing: [
                cx.observe(windows, |this, windows, cx| {
                    this.windows_moved(&windows, cx)
                }),
                cx.observe(nets, |this, _, cx| {
                    if let Some(windows) = this.windows.upgrade() {
                        this.windows_moved(&windows, cx)
                    }
                }),
            ],
        };
        this.windows_moved(windows, cx);
        this
    }

    fn windows_moved(&mut self, windows: &Entity<Windows>, cx: &mut Context<Self>) {
        let mut followed = HashMap::new();
        for seating in windows.read(cx).seatings() {
            self.follow(&seating.desk, &mut followed, cx);
            self.follow(&seating.sidebar, &mut followed, cx);
            self.follow(&seating.bell, &mut followed, cx);
            self.follow(&seating.over_all, &mut followed, cx);
            self.follow(&seating.overlays, &mut followed, cx);
            self.follow(&seating.net.rail, &mut followed, cx);
        }
        self.followed = followed;
        let held = self.nets.read(cx).held();
        let seats: Vec<Entity<Seats>> = held.into_iter().map(|net| net.seats).collect();
        self.heard.retain(|(heard, _)| seats.contains(heard));
        for seats in seats {
            let heard = self.heard.iter().any(|(heard, _)| *heard == seats);
            if !heard {
                let answering = cx.subscribe(&seats, |this, seats, event: &SeatsEvent, cx| {
                    this.answer(&seats, event, cx)
                });
                self.heard.push((seats, answering));
            }
        }
        self.reconcile(cx);
    }

    fn follow<T: 'static>(
        &mut self,
        entity: &Entity<T>,
        followed: &mut HashMap<EntityId, Subscription>,
        cx: &mut Context<Self>,
    ) {
        let id = entity.entity_id();
        let following = self
            .followed
            .remove(&id)
            .unwrap_or_else(|| cx.observe(entity, |this, _, cx| this.reconcile(cx)));
        followed.insert(id, following);
    }

    fn reconcile(&mut self, cx: &mut Context<Self>) {
        let Some(windows) = self.windows.upgrade() else {
            return;
        };
        let keeps_above = crate::shell::windows::can_keep_above(cx);
        let (layouts, handles, front, nets) = {
            let windows = windows.read(cx);
            type Held = (
                Seating,
                Layout,
                Placed,
                Entity<Seats>,
                [Option<Hosted>; 3],
                String,
            );
            let layouts: Vec<Held> = (windows.seatings().into_iter())
                .map(|seating| {
                    let placed = Placed {
                        float_min: windows.float_min(seating.key),
                        on_top: windows.on_top(seating.key),
                        keeps_above,
                        hidden: seating.covered || !windows.presented(seating.key),
                        text_size: None,
                        over_window: false,
                        screen_past: Default::default(),
                        home_bar: Default::default(),
                        before: false,
                        notices: None,
                        card: false,
                        over_all: OverAll::Nowhere,
                    };
                    let layout = seating.desk.read(cx).get().clone();
                    let slots = [&seating.sidebar, &seating.bell, &seating.over_all];
                    let hosted = slots.map(|slot| slot.read(cx).hosted());
                    let chain = seating.net.session.read(cx).get().chain.clone();
                    let seats = seating.net.seats.clone();
                    (seating, layout, placed, seats, hosted, chain)
                })
                .collect();
            let held = self.nets.read(cx).held();
            let nets: Vec<Entity<Seats>> = held.into_iter().map(|net| net.seats).collect();
            (layouts, windows.handles().clone(), windows.front(), nets)
        };
        let mut slotted = BTreeMap::new();
        let mut came_empty = Vec::new();
        let mut under_an_overlay: Vec<(Entity<Seats>, u64, bool)> = Vec::new();
        let mut wanted: Vec<(Entity<Seats>, BTreeMap<u64, Place>)> = nets
            .into_iter()
            .map(|seats| (seats, BTreeMap::new()))
            .collect();
        let stay_over_all: Vec<(EntityId, &'static str)> = (layouts.iter())
            .filter_map(|(_, _, _, seats, [_, _, over_all], _)| {
                Some((seats.entity_id(), over_all.as_ref()?.program))
            })
            .collect();
        for (seating, layout, placed, seats, [sidebar, bell, over_all], chain) in &layouts {
            let (key, on_desk) = (seating.key, seating.kind == WindowKind::Console);
            let Some((_, places)) = wanted.iter_mut().find(|(held, _)| held == seats) else {
                continue;
            };
            let window = handles.get(&key).copied();
            let in_front = front == Some(key) && !seating.covered;
            let is_under = seating.overlays.read(cx).get().is_some();
            let empty_tab = seating.net.rail.read(cx).empty_tab().page();
            let program_of = |pane: &Pane| match pane.is_empty() {
                true => empty_tab.map(|(named, _)| self.stood_empty(pane).unwrap_or(named)),
                false => pane.program(),
            };
            let views = (layout.panes.iter().enumerate())
                .filter_map(|(index, pane)| Some((index, pane, program_of(pane)?)));
            for (index, pane, program) in views {
                let body = view_body(on_desk, layout, index);
                let covered = layout.covered(index);
                let seen = in_front && !covered;
                let window = window.map(|window| (window, body, seen));
                let placed = Placed {
                    hidden: placed.hidden || covered,
                    text_size: pane.text_size,
                    before: seating.desk.read(cx).before(pane.instance),
                    over_all: match stay_over_all.contains(&(seats.entity_id(), program)) {
                        true => OverAll::Elsewhere,
                        false => OverAll::Nowhere,
                    },
                    ..*placed
                };
                places.insert(pane.instance, (program, window, placed));
                under_an_overlay.push((seats.clone(), pane.instance, is_under));
                if let Some((_, route)) = empty_tab.filter(|_| pane.is_empty()) {
                    let seat = (program, pane.instance);
                    if self.stood_empty(pane).is_none() {
                        came_empty.push((seating.net.network.clone(), seat, route.to_owned()));
                    }
                    slotted.insert(seat, (chain.clone(), slot::Seated::Tab));
                }
            }
            if let Some(sidebar) = sidebar {
                let window = window.map(|window| (window, sidebar.body, in_front));
                let placed = Placed {
                    over_window: true,
                    ..*placed
                };
                places.insert(sidebar.instance, (sidebar.program, window, placed));
                let number = u32::try_from(key.0).unwrap_or(u32::MAX);
                let seated = slot::Seated::Sidebar(number);
                slotted.insert((sidebar.program, sidebar.instance), (chain.clone(), seated));
            }
            let overlays = seating.overlays.read(cx);
            if let Some(card) = overlays.card() {
                let shown = *overlays.get() == Some(Overlay::Card(card.instance));
                let window = window.map(|window| (window, card.body, in_front && shown));
                let placed = Placed {
                    hidden: placed.hidden || !shown,
                    over_window: true,
                    card: true,
                    ..*placed
                };
                places.insert(card.instance, (card.program, window, placed));
                under_an_overlay.push((seats.clone(), card.instance, true));
            }
            if let Some(bell) = bell {
                let is_open = bell_is_open(seating.overlays.read(cx));
                let window = window.map(|window| (window, bell.body, in_front && is_open));
                let placed = Placed {
                    hidden: placed.hidden || !is_open,
                    over_window: true,
                    notices: Some(FrameLayout::Fit),
                    ..*placed
                };
                places.insert(bell.instance, (bell.program, window, placed));
            }
            if let Some(over_all) = over_all {
                let window = window.map(|window| (window, over_all.body, in_front));
                let calls = seating.over_all.read(cx).calls();
                let placed = Placed {
                    over_window: true,
                    over_all: OverAll::Here { calls },
                    ..*placed
                };
                places.insert(over_all.instance, (over_all.program, window, placed));
                under_an_overlay.push((seats.clone(), over_all.instance, is_under));
            }
        }
        for (program, instance) in self.slotted.keys() {
            let still_seated = slotted.contains_key(&(*program, *instance));
            if !still_seated {
                slot::unseat(program, *instance);
            }
        }
        for ((program, instance), (chain, seated)) in &slotted {
            slot::seat(chain, program, *instance, *seated);
        }
        self.slotted = slotted;
        for (network, (program, instance), route) in came_empty {
            crate::runtime::route_to(&network, program, instance, route);
        }
        for (seats, places) in wanted {
            seats.update(cx, |seats, cx| seats.place(places, cx));
        }
        if pages_lie_over_the_window() {
            for (seats, instance, is_under) in under_an_overlay {
                let seat = seats.read(cx).seat(instance);
                if let Some(seat) = seat {
                    seat.update(cx, |seat, cx| seat.set_web_covered(is_under, cx));
                }
            }
        }
    }

    /// Whose view filled the empty `pane` before, which stays there whatever the sidebar is by now.
    fn stood_empty(&self, pane: &Pane) -> Option<&'static str> {
        let mut held = self.slotted.keys();
        let seat = held.find(|(_, instance)| *instance == pane.instance);
        seat.map(|(program, _)| *program)
    }

    fn turning_from(&mut self, windows: &Entity<Windows>, instance: u64, cx: &App) {
        self.turning.entry(instance).or_insert_with(|| {
            named(windows, instance, cx)
                .map(|(.., named)| named)
                .unwrap_or_default()
        });
    }

    fn answer(&mut self, seats: &Entity<Seats>, event: &SeatsEvent, cx: &mut Context<Self>) {
        let Some(windows) = self.windows.upgrade() else {
            return;
        };
        let Some(on) = windows.read(cx).net_asking(seats, cx) else {
            return;
        };
        let leaving = match event {
            SeatsEvent::Navigate(instance, Navigation::Back | Navigation::Done) => Some(*instance),
            _ => None,
        };
        if leaving.is_some_and(|instance| {
            windows.update(cx, |windows, cx| windows.close_card(instance, cx))
        }) {
            return;
        }
        if let Some(instance) = opens_from(event) {
            if is_covered(&windows, instance, cx) {
                return;
            }
            let shows_a_place = matches!(event, SeatsEvent::Show(..));
            windows.update(cx, |windows, cx| {
                if shows_a_place {
                    windows.close_card(instance, cx);
                }
                windows.leave_the_bell(instance, shows_a_place, cx)
            });
        }
        match event {
            SeatsEvent::Title(instance, title) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    self.turning_from(&windows, *instance, cx);
                    desk.update(cx, |desk, cx| desk.say_title(*instance, title.clone(), cx));
                }
            }
            SeatsEvent::Showing(instance, route) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    self.turning_from(&windows, *instance, cx);
                    desk.update(cx, |desk, cx| {
                        desk.set_showing(*instance, route.clone(), cx)
                    });
                    let seat = seats.read(cx).seat(*instance);
                    let asked = seat
                        .map(|seat| seat.update(cx, |seat, cx| seat.ask_item(route.clone(), cx)));
                    match asked {
                        Some(ItemAsked::Asked(ask)) => _ = self.asked.insert(*instance, ask),
                        _ => {
                            self.asked.remove(instance);
                            desk.update(cx, |desk, cx| desk.set_item(*instance, route.clone(), cx));
                        }
                    }
                }
            }
            SeatsEvent::Item(instance, ask, item) => {
                let its_current_ask = self.asked.get(instance) == Some(ask);
                if !its_current_ask {
                    windows.update(cx, |windows, cx| windows.item_named(*ask, item.clone(), cx));
                }
                let desk = its_current_ask
                    .then(|| holding(&windows, *instance, cx))
                    .flatten();
                if let Some(desk) = desk {
                    self.asked.remove(instance);
                    self.turning_from(&windows, *instance, cx);
                    desk.update(cx, |desk, cx| desk.set_item(*instance, item.clone(), cx));
                }
            }
            SeatsEvent::Turned(instance) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    desk.update(cx, |desk, cx| desk.turned(*instance, cx));
                }
                if let Some(before) = self.turning.remove(instance) {
                    tell_opened(&windows, *instance, before, cx);
                }
            }
            SeatsEvent::GoesOn(_) => {}
            SeatsEvent::Came(instance) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    desk.update(cx, |desk, cx| desk.came(*instance, cx));
                }
                windows.update(cx, |windows, cx| windows.welcome(cx));
            }
            SeatsEvent::Stopped(instance) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    desk.update(cx, |desk, cx| desk.stopped(*instance, cx));
                }
                windows.update(cx, |windows, cx| windows.welcome(cx));
            }
            SeatsEvent::CloseItem(instance, item) => {
                windows.update(cx, |windows, cx| {
                    windows.close_item(*instance, &item.program, &item.item, cx)
                });
            }
            SeatsEvent::Create(asker, ask, program) => {
                let opened = windows.update(cx, |windows, cx| {
                    windows.open_to_create(*asker, program, cx)
                });
                match opened {
                    Some((chain, instance)) => create::hand(&chain, *ask, instance),
                    None => create::end(*ask),
                }
            }
            SeatsEvent::Seated(program) => {
                let desks: Vec<_> = (windows.read(cx).seatings().into_iter())
                    .map(|seating| seating.desk)
                    .filter(|desk| desk.read(cx).holds(*program))
                    .collect();
                for desk in desks {
                    desk.update(cx, |desk, cx| desk.settle(cx));
                }
            }
            SeatsEvent::OpenLink(program, instance, link) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link(&on, link, Some((program, *instance)), cx)
                });
            }
            SeatsEvent::OpenLinkFrom(program, instance, link, origin) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_from(&on, link, Some((program, *instance)), *origin, cx)
                });
            }
            SeatsEvent::OpenWindow(program, instance, link) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_window(&on, link, Some((program, *instance)), cx)
                });
            }
            SeatsEvent::OpenPane(program, instance, link) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_pane(&on, link, Some((program, *instance)), cx)
                });
            }
            SeatsEvent::OpenAside(program, instance, link) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_aside(&on, link, Some((program, *instance)), cx)
                });
            }
            SeatsEvent::OpenCard(_, instance, link) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_card(&on, *instance, link, cx)
                });
            }
            SeatsEvent::OpenHeld(instance, notice, place) => {
                windows.update(cx, |windows, cx| {
                    windows.open_listed(&on, *instance, notice, *place, cx)
                });
            }
            SeatsEvent::Show(_, _, view_wire::methods::Place::Account) => {
                windows.update(cx, |windows, cx| windows.show_account_of(&on, cx));
            }
            SeatsEvent::Show(_, _, view_wire::methods::Place::AddDevice) => {
                windows.update(cx, |windows, cx| windows.show_add_device(&on, cx));
            }
            SeatsEvent::Show(
                _,
                _,
                place @ (view_wire::methods::Place::CameraSettings
                | view_wire::methods::Place::MicrophoneSettings),
            ) => {
                if let Some(page) = crate::render::av::settings_page(place) {
                    ducktape_host::contract::open_web_page(page, cx);
                }
            }
            SeatsEvent::Show(_, _, view_wire::methods::Place::Page(key)) => {
                windows.update(cx, |windows, cx| windows.show_own_page(&on, key, cx));
            }
            SeatsEvent::Float(instance, float) => {
                let body = size(px(float.width as f32), px(float.height as f32));
                let min = size(px(float.min_width as f32), px(float.min_height as f32));
                windows.update(cx, |windows, cx| {
                    windows.float(*instance, body, min, float.on_top, cx)
                });
            }
            SeatsEvent::Unfloat(instance) => {
                windows.update(cx, |windows, cx| windows.unfloat(*instance, cx));
            }
            SeatsEvent::Left(instance, stood) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    desk.update(cx, |desk, _| desk.left_at(*instance, stood.clone()));
                }
            }
            SeatsEvent::Navigate(instance, Navigation::Done) => {
                windows.update(cx, |windows, cx| windows.done(*instance, cx));
            }
            SeatsEvent::Navigate(instance, step) => {
                let desk = holding(&windows, *instance, cx);
                let stood = desk.and_then(|desk| {
                    desk.update(cx, |desk, cx| desk.navigate(*instance, step.clone(), cx))
                });
                let seat = seats.read(cx).seat(*instance);
                if let (Some(stood), Some(seat)) = (stood, seat) {
                    seat.update(cx, |seat, cx| seat.stepped_back_to(stood, cx));
                }
            }
        }
    }
}

type Shown = (u32, String, &'static str, Named);

fn named(windows: &Entity<Windows>, instance: u64, cx: &App) -> Option<Shown> {
    (windows.read(cx).seatings().iter()).find_map(|seating| {
        let layout = seating.desk.read(cx).get();
        let pane = layout.panes.iter().find(|pane| pane.instance == instance)?;
        let chain = seating.net.session.read(cx).get().chain.clone();
        let window = u32::try_from(seating.key.0).unwrap_or(u32::MAX);
        let named = Named {
            item: pane.item_here().map(str::to_owned),
            title: pane.title().map(str::to_owned),
        };
        Some((window, chain, pane.program()?, named))
    })
}

fn tell_opened(windows: &Entity<Windows>, instance: u64, before: Named, cx: &mut App) {
    let Some((window, chain, program, now)) = named(windows, instance, cx) else {
        return;
    };
    let told = opening((window, program), before, now, |item| {
        windows.update(cx, |windows, _| windows.origin_of_opening(instance, item))
    });
    if let Some((showing, origin)) = told {
        slot::opened(&chain, showing, origin);
    }
}

/// The view that asks to have something opened.
fn opens_from(event: &SeatsEvent) -> Option<u64> {
    match event {
        SeatsEvent::OpenLink(_, instance, _)
        | SeatsEvent::OpenLinkFrom(_, instance, ..)
        | SeatsEvent::OpenWindow(_, instance, _)
        | SeatsEvent::OpenCard(_, instance, _)
        | SeatsEvent::OpenPane(_, instance, _)
        | SeatsEvent::OpenAside(_, instance, _)
        | SeatsEvent::OpenHeld(instance, ..)
        | SeatsEvent::Show(_, instance, _) => Some(*instance),
        _ => None,
    }
}

fn is_covered(windows: &Entity<Windows>, instance: u64, cx: &App) -> bool {
    (windows.read(cx).seatings().iter())
        .any(|seating| seating.covered && seating.holds(instance, cx))
}

/// The shell frames an artifact's page itself, above all this app draws, so one has to go out of sight
/// for a menu or the launcher to be seen over it.
fn pages_lie_over_the_window() -> bool {
    ducktape_host::contract::os().artifact_frames().is_some()
}

/// The desk of the pane that the view `instance` is, which a page in an empty tab is not.
fn holding(windows: &Entity<Windows>, instance: u64, cx: &App) -> Option<Entity<Desk>> {
    (windows.read(cx).seatings().into_iter())
        .map(|seating| seating.desk)
        .find(|desk| {
            desk.read(cx)
                .get()
                .panes
                .iter()
                .any(|pane| pane.instance == instance && !pane.is_empty())
        })
}
