//! The desktop's half of the seats: which view panes exist, and in which
//! window, is the windows' desks' to say. `DeskSeats` follows `Windows`
//! and every window's `Desk`, tells the shared `Seats` where each pane's
//! seat is placed (`Seats::place`: its window, floated by its view or
//! not, kept on top or not), and answers what a seat asks of the
//! windows (`SeatsEvent`): a title to the desk holding its pane, a view
//! seated to the desks holding it, a link or a float to `Windows`.
use super::{Desk, Hosted, Seats, Windows};
use crate::runtime::{ItemAsked, Placed, WindowKey, act, create, slot};
use crate::shell::WindowKind;
use crate::shell::layers::view_body;
use crate::ui::layout::Layout;
use ducktape_host::session::{Place, SeatsEvent};
use gpui_kit::{App, Context, Entity, EntityId, Subscription, WeakEntity, px, size};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) struct DeskSeats {
    windows: WeakEntity<Windows>,
    followed: HashMap<EntityId, Subscription>,
    slotted: BTreeMap<(&'static str, u64), (String, u32)>,
    asked: BTreeMap<u64, u64>,
    turning: BTreeMap<u64, Named>,
    origins: BTreeMap<u64, u64>,
    heard: Vec<(Entity<Seats>, Subscription)>,
    _observing: Subscription,
}

impl DeskSeats {
    pub(crate) fn new(windows: &Entity<Windows>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            windows: windows.downgrade(),
            followed: HashMap::new(),
            slotted: BTreeMap::new(),
            asked: BTreeMap::new(),
            turning: BTreeMap::new(),
            origins: BTreeMap::new(),
            heard: Vec::new(),
            _observing: cx.observe(windows, |this, windows, cx| {
                this.windows_moved(&windows, cx)
            }),
        };
        this.windows_moved(windows, cx);
        this
    }

    fn windows_moved(&mut self, windows: &Entity<Windows>, cx: &mut Context<Self>) {
        let owned: Vec<_> = windows
            .read(cx)
            .by_window()
            .values()
            .map(|own| (own.desk.clone(), own.sidebar.clone()))
            .collect();
        let mut followed = HashMap::new();
        for (desk, sidebar) in owned {
            self.follow(&desk, &mut followed, cx);
            self.follow(&sidebar, &mut followed, cx);
        }
        self.followed = followed;
        let seats: Vec<Entity<Seats>> = windows
            .read(cx)
            .nets()
            .into_iter()
            .map(|net| net.seats)
            .collect();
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
            type Held = (Layout, bool, Placed, Entity<Seats>, Option<Hosted>, String);
            let layouts: BTreeMap<WindowKey, Held> = windows
                .by_window()
                .iter()
                .map(|(key, own)| {
                    let on_desk = own.kind == WindowKind::Console;
                    let placed = Placed {
                        float_min: windows.float_min(*key),
                        on_top: windows.on_top(*key),
                        keeps_above,
                        hidden: !windows.presented(*key),
                        text_size: None,
                        over_window: false,
                    };
                    let layout = own.desk.read(cx).get().clone();
                    let sidebar = own.sidebar.read(cx).hosted();
                    let chain = own.net.session.read(cx).get().chain.clone();
                    let seats = own.net.seats.clone();
                    let held = (layout, on_desk, placed, seats, sidebar, chain);
                    (*key, held)
                })
                .collect();
            let nets: Vec<Entity<Seats>> =
                windows.nets().into_iter().map(|net| net.seats).collect();
            (layouts, windows.handles().clone(), windows.front(), nets)
        };
        let live: BTreeSet<u64> = (layouts.values())
            .flat_map(|held| held.0.panes.iter().map(|pane| pane.instance))
            .collect();
        self.origins.retain(|instance, _| live.contains(instance));
        let mut slotted = BTreeMap::new();
        let mut wanted: Vec<(Entity<Seats>, BTreeMap<u64, Place>)> = nets
            .into_iter()
            .map(|seats| (seats, BTreeMap::new()))
            .collect();
        for (key, (layout, on_desk, placed, seats, sidebar, chain)) in &layouts {
            let Some((_, places)) = wanted.iter_mut().find(|(held, _)| held == seats) else {
                continue;
            };
            let window = handles.get(key).copied();
            let in_front = front == Some(*key);
            let views = layout
                .panes
                .iter()
                .enumerate()
                .filter(|(_, pane)| pane.is_view());
            for (index, pane) in views {
                let body = view_body(*on_desk, layout, index);
                let window = window.map(|window| (window, body, in_front));
                let covered = layout.covered(index, *on_desk);
                let placed = Placed {
                    hidden: placed.hidden || covered,
                    text_size: pane.text_size,
                    ..*placed
                };
                places.insert(pane.instance, (pane.program, window, placed));
            }
            if let Some(sidebar) = sidebar {
                let window = window.map(|window| (window, sidebar.body, in_front));
                let placed = Placed {
                    over_window: true,
                    ..*placed
                };
                places.insert(sidebar.instance, (sidebar.program, window, placed));
                let number = u32::try_from(key.0).unwrap_or(u32::MAX);
                slotted.insert((sidebar.program, sidebar.instance), (chain.clone(), number));
            }
        }
        for (program, instance) in self.slotted.keys() {
            let still_seated = slotted.contains_key(&(*program, *instance));
            if !still_seated {
                slot::unseat(program, *instance);
            }
        }
        for ((program, instance), (chain, window)) in &slotted {
            slot::seat(chain, program, *instance, *window);
        }
        self.slotted = slotted;
        for (seats, places) in wanted {
            seats.update(cx, |seats, cx| seats.place(places, cx));
        }
    }

    fn turning_from(&mut self, windows: &Entity<Windows>, instance: u64, cx: &App) {
        self.turning
            .entry(instance)
            .or_insert_with(|| named(windows, instance, cx));
    }

    fn answer(&mut self, seats: &Entity<Seats>, event: &SeatsEvent, cx: &mut Context<Self>) {
        let Some(windows) = self.windows.upgrade() else {
            return;
        };
        match event {
            SeatsEvent::Title(instance, title) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    self.turning_from(&windows, *instance, cx);
                    desk.update(cx, |desk, cx| desk.set_title(*instance, title.clone(), cx));
                }
            }
            SeatsEvent::Showing(instance, route) => {
                let origin = windows.update(cx, |windows, _| windows.take_origin(*instance));
                match origin {
                    Some(origin) => _ = self.origins.insert(*instance, origin),
                    None => _ = self.origins.remove(instance),
                }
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
                if let Some(before) = self.turning.remove(instance) {
                    let origin = self.origins.get(instance).copied();
                    if tell_opened(&windows, *instance, before, origin, cx) {
                        self.origins.remove(instance);
                    }
                }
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
                let desks: Vec<_> = windows
                    .read(cx)
                    .by_window()
                    .values()
                    .map(|own| own.desk.clone())
                    .filter(|desk| desk.read(cx).holds(program))
                    .collect();
                for desk in desks {
                    desk.update(cx, |desk, cx| desk.settle(cx));
                }
            }
            SeatsEvent::OpenLink(program, instance, link) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link(link, Some((program, *instance)), cx)
                });
            }
            SeatsEvent::OpenLinkFrom(program, instance, link, origin) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_from(link, Some((program, *instance)), *origin, cx)
                });
            }
            SeatsEvent::Act(asker, ask, program, item, link) => {
                let opened = windows.update(cx, |windows, cx| {
                    windows.open_to_act(*asker, program, item, link, cx)
                });
                match opened {
                    Some((chain, instance)) => act::hand(&chain, *ask, instance),
                    None => act::end(*ask),
                }
            }
            SeatsEvent::OpenWindow(program, instance, link) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_window(link, Some((program, *instance)), cx)
                });
            }
            SeatsEvent::OpenPane(program, instance, link, in_front) => {
                windows.update(cx, |windows, cx| {
                    windows.open_link_pane(link, Some((program, *instance)), *in_front, cx)
                });
            }
            SeatsEvent::OpenArtifact(_, instance, link) => {
                let beside = holding(&windows, *instance, cx);
                windows.update(cx, |windows, cx| windows.open_artifact(beside, link, cx));
            }
            SeatsEvent::Show(_, _, view_wire::methods::Place::Account) => {
                windows.update(cx, |windows, cx| windows.show_account_asked_by(seats, cx));
            }
            SeatsEvent::Show(_, _, view_wire::methods::Place::AddDevice) => {
                windows.update(cx, |windows, cx| windows.show_add_device(cx));
            }
            SeatsEvent::Show(
                _,
                _,
                place @ (view_wire::methods::Place::CameraSettings
                | view_wire::methods::Place::MicrophoneSettings),
            ) => {
                if let Some(page) = crate::render::av::settings_page(*place) {
                    ducktape_host::contract::open_web_page(page, cx);
                }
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
            SeatsEvent::Navigate(instance, step) => {
                if let Some(desk) = holding(&windows, *instance, cx) {
                    desk.update(cx, |desk, cx| desk.navigate(*instance, step.clone(), cx));
                }
            }
        }
    }
}

type Named = Option<(u32, String, &'static str, Option<String>, Option<String>)>;

fn named(windows: &Entity<Windows>, instance: u64, cx: &App) -> Named {
    windows.read(cx).by_window().iter().find_map(|(key, own)| {
        let layout = own.desk.read(cx).get();
        let pane = layout.panes.iter().find(|pane| pane.instance == instance)?;
        let chain = own.net.session.read(cx).get().chain.clone();
        let window = u32::try_from(key.0).unwrap_or(u32::MAX);
        Some((
            window,
            chain,
            pane.program,
            pane.item.clone(),
            pane.title.clone(),
        ))
    })
}

fn tell_opened(
    windows: &Entity<Windows>,
    instance: u64,
    before: Named,
    origin: Option<u64>,
    cx: &App,
) -> bool {
    let Some((window, chain, program, item, title)) = named(windows, instance, cx) else {
        return false;
    };
    let (was_item, was_title) = before
        .map(|(.., item, title)| (item, title))
        .unwrap_or_default();
    let told = opening(
        (was_item.as_deref(), was_title.as_deref()),
        (item.as_deref(), title.as_deref()),
    );
    let (Some(retitled), Some(item)) = (told, item) else {
        return false;
    };
    let before = match retitled {
        true => String::new(),
        false => was_item.unwrap_or_default(),
    };
    let showing = view_wire::methods::SlotShowing {
        window,
        program: program.to_owned(),
        item,
        title: title.unwrap_or_default(),
        retitled,
        before,
    };
    slot::opened(&chain, showing, origin);
    true
}

fn opening(
    before: (Option<&str>, Option<&str>),
    after: (Option<&str>, Option<&str>),
) -> Option<bool> {
    after.0?;
    match before.0 == after.0 {
        false => Some(false),
        true => (before.1 != after.1).then_some(true),
    }
}

fn holding(windows: &Entity<Windows>, instance: u64, cx: &App) -> Option<Entity<Desk>> {
    windows
        .read(cx)
        .by_window()
        .values()
        .map(|own| own.desk.clone())
        .find(|desk| {
            desk.read(cx)
                .get()
                .panes
                .iter()
                .any(|pane| pane.instance == instance)
        })
}

#[cfg(test)]
mod tests {
    use super::opening;

    #[test]
    fn a_pane_tells_an_opening_as_its_item_comes_and_a_retitle_as_its_items_title_moves() {
        let general = (Some("general"), Some("#general"));
        assert_eq!(opening((None, None), general), Some(false));
        assert_eq!(
            opening((Some("all"), Some("#general")), general),
            Some(false)
        );
        assert_eq!(opening(general, general), None, "nothing moved");
        assert_eq!(
            opening((Some("general"), Some("#lobby")), general),
            Some(true)
        );
        assert_eq!(
            opening((Some("all"), Some("#all")), (None, Some("#general"))),
            None,
            "a pane between places tells nothing: its title waits for its item"
        );
    }
}
