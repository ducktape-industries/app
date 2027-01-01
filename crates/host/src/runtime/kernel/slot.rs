//! `slot.*`: what the view in a console's sidebar slot hears of its network's windows, programs and
//! notices, and hands back for Search and the person's choices; and what the same program's notifier,
//! run on every network, hears of the text typed in Search or asked beside it and hands back for it. What
//! the person presses for that notifier to do is in [`errands`].
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub mod errands;

type Watch<T> = tokio::sync::watch::Sender<T>;
type Windows = (Option<u32>, Vec<methods::SlotWindow>);
type Hearers = HashMap<String, Vec<tokio::sync::mpsc::UnboundedSender<methods::SlotShowingFrom>>>;

pub const ROLE: &str = "sidebar";

#[derive(Default)]
struct Slot {
    seats: BTreeMap<(&'static str, u64), (String, Seated)>,
    windows: HashMap<String, Watch<Windows>>,
    rails: HashMap<String, Watch<methods::SlotRail>>,
    readers: HashMap<String, Tongue>,
    doorless: HashMap<String, Watch<methods::SlotDoorless>>,
    unread: HashMap<String, Watch<methods::SlotUnread>>,
    choices: Watch<methods::Choices>,
    findable: BTreeMap<(&'static str, u64), Vec<methods::Findable>>,
    offers: HashMap<String, Watch<()>>,
    typed: Watch<methods::SlotTyped>,
    asked: u64,
    finders: HashMap<String, Finder>,
    listened: u64,
    boards: HashMap<String, errands::Board>,
    opened: Hearers,
    greeted: BTreeSet<String>,
}

/// What the notifier that listens on a network found last for the text typed, what it answered each ask
/// that stands, and which listening of it that is, so one that ends takes no later one's with it.
struct Finder {
    listening: u64,
    found: methods::SlotFound,
    answers: Watch<BTreeMap<u64, methods::SlotFound>>,
}

impl Finder {
    fn new(listening: u64) -> Self {
        Self {
            listening,
            found: methods::SlotFound::default(),
            answers: Watch::default(),
        }
    }
}

/// Held while somebody waits for what a text asked beside the typed one finds.
struct Ask(u64);

impl Drop for Ask {
    fn drop(&mut self) {
        let slot = slot();
        (slot.typed).send_modify(|now| now.asks.retain(|ask| ask.id != self.0));
        for finder in slot.finders.values() {
            (finder.answers).send_if_modified(|answers| answers.remove(&self.0).is_some());
        }
    }
}

/// Held while a notifier listens on `chain`; what it found goes as it ends.
struct Listens {
    chain: String,
    listening: u64,
}

impl Drop for Listens {
    fn drop(&mut self) {
        let mut slot = slot();
        let last = slot.finders.get(&self.chain);
        if last.is_some_and(|finder| finder.listening == self.listening) {
            slot.finders.remove(&self.chain);
            watch(&mut slot.offers, &self.chain).send_replace(());
        }
    }
}

pub(super) fn watch<'a, T: Default>(
    map: &'a mut HashMap<String, Watch<T>>,
    chain: &str,
) -> &'a Watch<T> {
    map.entry(chain.to_owned())
        .or_insert_with(|| tokio::sync::watch::channel(T::default()).0)
}

fn slot() -> std::sync::MutexGuard<'static, Slot> {
    static SLOT: OnceLock<Mutex<Slot>> = OnceLock::new();
    SLOT.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where a seat of the `sidebar` role's view stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seated {
    /// In the sidebar slot of a window, by the window's number.
    Sidebar(u32),
    /// In an empty tab, with the page it has for one: no window's sidebar.
    Tab,
}

pub(in crate::runtime) fn stands_in_a_tab(program: &'static str, instance: u64) -> bool {
    let slot = slot();
    let seat = slot.seats.get(&(program, instance));
    seat.is_some_and(|(_, seated)| *seated == Seated::Tab)
}

pub fn seat(chain: &str, program: &'static str, instance: u64, seated: Seated) {
    let mut slot = slot();
    let seat = (program, instance);
    let was = slot.seats.insert(seat, (chain.to_owned(), seated));
    let was = was.map(|(on, _)| on);
    if (was.as_deref() != Some(chain)) & slot.findable.contains_key(&seat) {
        for moved in was.as_deref().into_iter().chain([chain]) {
            watch(&mut slot.offers, moved).send_replace(());
        }
    }
}

pub fn unseat(program: &'static str, instance: u64) {
    let mut slot = slot();
    let seated = slot.seats.remove(&(program, instance));
    let withdrawn = slot.findable.remove(&(program, instance));
    if let (Some((chain, _)), Some(_)) = (seated, withdrawn) {
        watch(&mut slot.offers, &chain).send_replace(());
    }
}

/// What the views of `chain` offer Search moved: `Findable` rows here, acts in `acts`.
pub(super) fn offers_moved(chain: &str) {
    watch(&mut slot().offers, chain).send_replace(());
}

/// Told at each move of what the views of `chain` offer Search from here on.
pub(crate) fn follow_offers(chain: &str) -> tokio::sync::watch::Receiver<()> {
    watch(&mut slot().offers, chain).subscribe()
}

pub fn seated_instances() -> Vec<(&'static str, u64)> {
    slot().seats.keys().copied().collect()
}

pub(in crate::runtime) fn seated(view: &View) -> bool {
    slot()
        .seats
        .get(&(view.program, view.instance))
        .is_some_and(|(chain, _)| *chain == view.connection.chain)
}

/// Whether the app greets a new account on `chain` and has yet to show it anything. What the network's
/// sidebar opens by itself then takes nobody from anywhere.
pub fn publish_greeting(chain: &str, greets: bool) {
    let mut slot = slot();
    if greets {
        slot.greeted.insert(chain.to_owned());
    } else {
        slot.greeted.remove(chain);
    }
}

pub fn greets_on(chain: &str) -> bool {
    slot().greeted.contains(chain)
}

pub(super) fn greets(view: &View) -> bool {
    seated(view) && greets_on(&view.connection.chain)
}

pub fn publish_windows(chain: &str, front: Option<u32>, windows: Vec<methods::SlotWindow>) {
    watch(&mut slot().windows, chain).send_if_modified(|now| {
        let next = (front, windows);
        let moved = *now != next;
        *now = next;
        moved
    });
}

pub fn publish_rail(chain: &str, rail: methods::SlotRail, reader: Tongue) {
    {
        let mut slot = slot();
        slot.readers.insert(chain.to_owned(), reader);
        watch(&mut slot.rails, chain).send_if_modified(|now| {
            let moved = *now != rail;
            *now = rail;
            moved
        });
    }
    create::republish(chain);
}

pub(super) fn reader(chain: &str) -> Tongue {
    slot().readers.get(chain).copied().unwrap_or_default()
}

pub fn publish_doorless(chain: &str, doorless: methods::SlotDoorless) {
    watch(&mut slot().doorless, chain).send_if_modified(|now| {
        let moved = *now != doorless;
        *now = doorless;
        moved
    });
}

pub(super) fn rail(chain: &str) -> methods::SlotRail {
    watch(&mut slot().rails, chain).borrow().clone()
}

pub(in crate::runtime) fn rail_from(
    chain: &str,
) -> tokio::sync::watch::Receiver<methods::SlotRail> {
    watch(&mut slot().rails, chain).subscribe()
}

pub fn publish_unread(chain: &str, unread: methods::SlotUnread) {
    watch(&mut slot().unread, chain).send_if_modified(|now| {
        let moved = *now != unread;
        *now = unread;
        moved
    });
}

pub fn publish_choices(choices: &methods::Choices) {
    slot().choices.send_if_modified(|now| {
        let moved = now != choices;
        now.clone_from(choices);
        moved
    });
}

pub fn opened(chain: &str, showing: methods::SlotShowing, origin: Option<u64>) {
    if let Some(hearers) = slot().opened.get_mut(chain) {
        let from = methods::SlotShowingFrom { showing, origin };
        hearers.retain(|hearer| hearer.send(from.clone()).is_ok());
    }
}

pub type Heard = tokio::sync::mpsc::UnboundedReceiver<methods::SlotShowingFrom>;

pub fn hear_opened(chain: &str) -> Heard {
    let (hearer, heard) = tokio::sync::mpsc::unbounded_channel();
    slot()
        .opened
        .entry(chain.to_owned())
        .or_default()
        .push(hearer);
    heard
}

pub(crate) fn findable(chain: &str) -> Vec<methods::Findable> {
    let slot = slot();
    let mut rows: Vec<methods::Findable> = Vec::new();
    let here = slot
        .findable
        .iter()
        .filter(|(seat, _)| slot.seats.get(seat).is_some_and(|(on, _)| on == chain));
    for (_, offered) in here {
        for row in offered {
            if !rows.iter().any(|kept| kept.link == row.link) {
                rows.push(row.clone());
            }
        }
    }
    rows
}

pub(super) fn set_findable(view: &mut View, id: u64, payload: &[u8]) {
    match methods::SetSlotFindable::decode_request(payload) {
        Ok(offered) => {
            let (seat, now) = ((view.program, view.instance), offered.rows.clone());
            let was = slot().findable.insert(seat, offered.rows);
            if was.unwrap_or_default() != now {
                offers_moved(&view.connection.chain);
            }
            view.reply(id, Ok(methods::SetSlotFindable::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(super) fn set_trails(view: &mut View, id: u64, payload: &[u8]) {
    match methods::SetSlotTrails::decode_request(payload) {
        Ok(handed) => {
            view.intents.push(Intent::Trails(handed.rows));
            view.reply(id, Ok(methods::SetSlotTrails::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(super) fn take_choices(view: &mut View, id: u64, payload: &[u8]) {
    match methods::TakeChoices::decode_request(payload) {
        Ok(taken) => {
            view.intents.push(Intent::Chosen(taken.choices));
            view.reply(id, Ok(methods::TakeChoices::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(in crate::runtime) fn finds(view: &View) -> bool {
    let runs_alone = view.instance == crate::runtime::notifier::INSTANCE;
    runs_alone && view.connection.on.roster().slotted() == Some(view.program)
}

pub fn publish_typed(text: &str) {
    slot().typed.send_if_modified(|now| {
        let moved = now.text != text;
        if moved {
            now.text = text.to_owned();
        }
        moved
    });
}

pub(crate) fn found(chain: &str) -> Option<methods::SlotFound> {
    let slot = slot();
    let finder = slot.finders.get(chain);
    finder.map(|finder| finder.found.clone())
}

pub async fn find(text: &str, chains: &[String]) -> HashMap<String, methods::SlotFound> {
    let (ask, asked) = {
        let mut slot = slot();
        slot.asked += 1;
        let id = slot.asked;
        let asked: Vec<_> = (chains.iter())
            .filter_map(|chain| {
                let finder = slot.finders.get(chain)?;
                Some((chain.clone(), finder.answers.subscribe()))
            })
            .collect();
        let text = text.to_owned();
        (slot.typed).send_modify(|now| now.asks.push(methods::SlotAsk { id, text }));
        (Ask(id), asked)
    };
    let mut found = HashMap::new();
    for (chain, mut answers) in asked {
        let answered = answers.wait_for(|answers| answers.contains_key(&ask.0));
        let answer = (answered.await.ok()).and_then(|answers| answers.get(&ask.0).cloned());
        found.extend(answer.map(|answer| (chain, answer)));
    }
    found
}

pub(super) fn follow_typed(view: &mut View, id: u64) {
    let chain = view.connection.chain.clone();
    let (typed, listens) = {
        let mut slot = slot();
        slot.listened += 1;
        let listening = slot.listened;
        (slot.finders).insert(chain.clone(), Finder::new(listening));
        watch(&mut slot.offers, &chain).send_replace(());
        (slot.typed.subscribe(), Listens { chain, listening })
    };
    follow_while(view, id, typed, listens);
}

pub(super) fn set_found(view: &mut View, id: u64, payload: &[u8]) {
    match methods::SetSlotFound::decode_request(payload) {
        Ok(found) => {
            hand_found(&view.connection.chain, found);
            view.reply(id, Ok(methods::SetSlotFound::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn hand_found(chain: &str, found: methods::SlotFound) {
    let mut slot = slot();
    let waits = |id: &u64| slot.typed.borrow().asks.iter().any(|ask| ask.id == *id);
    let is_waited_for = found.ask.as_ref().is_none_or(waits);
    let Some(finder) = slot.finders.get_mut(chain).filter(|_| is_waited_for) else {
        return;
    };
    if let Some(id) = found.ask {
        (finder.answers).send_modify(|answers| _ = answers.insert(id, found));
        return;
    }
    if finder.found != found {
        finder.found = found;
        watch(&mut slot.offers, chain).send_replace(());
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn find_for_test(chain: &str, found: methods::SlotFound) {
    (slot().finders.entry(chain.to_owned())).or_insert_with(|| Finder::new(0));
    hand_found(chain, found);
}

#[cfg(any(test, feature = "test-support"))]
pub fn asks_for_test() -> Vec<methods::SlotAsk> {
    slot().typed.borrow().asks.clone()
}

/// The window whose sidebar a seat is, 0 where it is none's.
fn here_of(slot: &Slot, program: &'static str, instance: u64) -> u32 {
    match slot.seats.get(&(program, instance)) {
        Some((_, Seated::Sidebar(window))) => *window,
        Some((_, Seated::Tab)) | None => 0,
    }
}

fn told(here: u32, (front, windows): &Windows) -> methods::SlotWindows {
    methods::SlotWindows {
        here,
        front: *front,
        windows: windows.clone(),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn windows_for_test(chain: &str, program: &'static str, instance: u64) -> methods::SlotWindows {
    let mut slot = slot();
    let here = here_of(&slot, program, instance);
    told(here, &watch(&mut slot.windows, chain).borrow())
}

#[cfg(any(test, feature = "test-support"))]
pub fn rail_for_test(chain: &str) -> methods::SlotRail {
    let mut slot = slot();
    watch(&mut slot.rails, chain).borrow().clone()
}

pub(super) fn follow_windows(view: &mut View, id: u64) {
    let (here, mut heard) = {
        let mut slot = slot();
        let here = here_of(&slot, view.program, view.instance);
        (
            here,
            watch(&mut slot.windows, &view.connection.chain).subscribe(),
        )
    };
    spawn_host_subscription(view, id, move |mut items| async move {
        loop {
            let now = told(here, &heard.borrow_and_update());
            let delivered = items.send(Ok(wire::encode(&now))).await;
            if !delivered {
                return;
            }
            if heard.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn follow_showing_from(view: &mut View, id: u64) {
    let mut heard = hear_opened(&view.connection.chain);
    spawn_host_subscription(view, id, move |mut items| async move {
        while let Some(from) = heard.recv().await {
            if !items.send(Ok(wire::encode(&from))).await {
                return;
            }
        }
    });
}

pub(super) fn close(view: &mut View, id: u64, payload: &[u8]) {
    match methods::CloseSlotItem::decode_request(payload) {
        Ok(item) => {
            super::super::notify::item_closed(view, &item.program, &item.item);
            view.intents.push(Intent::CloseItem(item));
            view.reply(id, Ok(methods::CloseSlotItem::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(super) fn follow_watched<T: serde::Serialize + Send + Sync + 'static>(
    view: &mut View,
    id: u64,
    watched: tokio::sync::watch::Receiver<T>,
) {
    follow_while(view, id, watched, ());
}

fn follow_while<T: serde::Serialize + Send + Sync + 'static, Held: Send + 'static>(
    view: &mut View,
    id: u64,
    mut watched: tokio::sync::watch::Receiver<T>,
    held: Held,
) {
    spawn_host_subscription(view, id, move |mut items| async move {
        let _held = held;
        loop {
            let now = wire::encode(&*watched.borrow_and_update());
            if !items.send(Ok(now)).await {
                return;
            }
            if watched.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn follow_rail(view: &mut View, id: u64) {
    let rail = watch(&mut slot().rails, &view.connection.chain).subscribe();
    follow_watched(view, id, rail);
}

pub(super) fn follow_doorless(view: &mut View, id: u64) {
    let doorless = watch(&mut slot().doorless, &view.connection.chain).subscribe();
    follow_watched(view, id, doorless);
}

pub(super) fn follow_choices(view: &mut View, id: u64) {
    let choices = slot().choices.subscribe();
    follow_watched(view, id, choices);
}

pub(super) fn follow_unread(view: &mut View, id: u64) {
    let unread = watch(&mut slot().unread, &view.connection.chain).subscribe();
    follow_watched(view, id, unread);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_view_seated_in_a_slot_on_its_own_network_is_the_slots() {
        let mut view = crate::runtime::kernel::tests::view();
        view.program = "slot-tests-seat";
        view.instance = 41;
        view.connection.chain = "slot-net".into();
        assert!(!seated(&view));
        seat("other-net", view.program, 41, Seated::Sidebar(1));
        assert!(!seated(&view), "seated for another network");
        seat("slot-net", view.program, 41, Seated::Sidebar(1));
        assert!(seated(&view));
        unseat(view.program, 41);
        assert!(!seated(&view));
    }

    #[test]
    fn host_methods_lists_the_slots_kinds_to_a_seated_view_alone() {
        let slot_kinds = |slotted| {
            let standing = hosted::Standing {
                slotted,
                ..Default::default()
            };
            hosted::hosted(standing)
                .into_iter()
                .filter(|kind| kind.starts_with("slot."))
                .collect::<Vec<_>>()
        };
        let expected: Vec<_> = (methods::ALL.iter())
            .chain(methods::former::ALL)
            .copied()
            .filter(|kind| kind.starts_with("slot."))
            .collect();
        assert!(slot_kinds(false).is_empty());
        assert!(expected.contains(&"slot.oldest_unread"));
        assert_eq!(slot_kinds(true), expected);
    }

    #[test]
    fn a_pane_change_is_heard_with_the_visit_that_opened_it() {
        let chain = "slot-from-net";
        let mut from = hear_opened(chain);
        let showing = methods::SlotShowing {
            window: 1,
            program: "chat".into(),
            item: "general".into(),
            title: "#general".into(),
            retitled: false,
            before: String::new(),
        };
        opened(chain, showing.clone(), Some(4));
        opened(chain, showing.clone(), None);
        let tagged = methods::SlotShowingFrom {
            showing: showing.clone(),
            origin: Some(4),
        };
        let untagged = methods::SlotShowingFrom {
            showing,
            origin: None,
        };
        assert_eq!(from.try_recv().ok(), Some(tagged));
        assert_eq!(from.try_recv().ok(), Some(untagged));
        assert!(from.try_recv().is_err());
    }

    #[test]
    fn handed_trails_go_to_the_shell_as_the_slot_views_intent() {
        let mut view = crate::runtime::kernel::tests::view();
        let rows = vec![methods::Trail {
            program: "chat".into(),
            item: "general".into(),
            within: vec!["Specs".into(), "Rooms".into()],
        }];
        let handed = methods::SlotTrails { rows: rows.clone() };
        set_trails(
            &mut view,
            1,
            &methods::SetSlotTrails::encode_request(&handed),
        );
        assert_eq!(view.intents, [Intent::Trails(rows)]);
    }

    #[test]
    fn what_other_devices_chose_goes_to_the_shell_as_the_slot_views_intent() {
        let mut view = crate::runtime::kernel::tests::view();
        let choices = vec![methods::Choice {
            name: "language".into(),
            number: 3,
            value: "\"ko\"".into(),
        }];
        let taken = methods::Choices {
            choices: choices.clone(),
        };
        take_choices(&mut view, 1, &methods::TakeChoices::encode_request(&taken));
        assert_eq!(view.intents, [Intent::Chosen(choices)]);
    }

    #[test]
    fn search_takes_each_link_once_from_the_slots_on_its_network() {
        let mut view = crate::runtime::kernel::tests::view();
        view.program = "slot-tests-find";
        view.connection.chain = "find-net".into();
        seat("find-net", view.program, 51, Seated::Sidebar(1));
        seat("find-net", view.program, 52, Seated::Sidebar(2));
        let offered = |links: &[&str]| {
            let rows = links
                .iter()
                .map(|link| methods::Findable {
                    title: (*link).to_owned(),
                    link: (*link).to_owned(),
                })
                .collect();
            methods::SetSlotFindable::encode_request(&methods::SlotFindable { rows })
        };
        view.instance = 51;
        set_findable(&mut view, 1, &offered(&["duck://a"]));
        view.instance = 52;
        set_findable(&mut view, 2, &offered(&["duck://a", "duck://b"]));
        let found = findable("find-net");
        let links: Vec<&str> = found.iter().map(|row| row.link.as_str()).collect();
        assert_eq!(links, ["duck://a", "duck://b"]);
        assert!(findable("elsewhere").is_empty());
        let mut moved = follow_offers("find-net");
        set_findable(&mut view, 3, &offered(&["duck://a", "duck://b"]));
        assert!(!moved.has_changed().unwrap(), "the same rows");
        unseat(view.program, 51);
        assert!(moved.has_changed().unwrap(), "a seat took its rows away");
        moved.mark_unchanged();
        seat("find-net-too", view.program, 52, Seated::Sidebar(1));
        assert!(
            moved.has_changed().unwrap(),
            "a seat went to another network"
        );
        unseat(view.program, 52);
        assert!(findable("find-net").is_empty());
    }
}
