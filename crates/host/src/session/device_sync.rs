//! This device's sync with its paired devices, the one owner of the sync's state: it holds the
//! device, keeps its inbox taken one message at a time, seals each following setting that moves
//! here for the others, and hands what arrives to the prefs.

use std::collections::BTreeMap;
use std::rc::Rc;

use device_sync::{Asking, Card, Device, DeviceId, DeviceKeys, Sending, State, Took};
use futures::future::BoxFuture;
use gpui_kit::{Context, Entity, Subscription, Task, WeakEntity};
use serde_json::Value;

use super::{Prefs, Session, SessionEvent, Slice, on_runtime};
use crate::backend::device_sync::{self as kept, Kept, Relay, Taken, Unreached};
use crate::contract::KeyRefusal;

/// Where this device's inbox stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Inbox {
    /// The sync keys are being read from the OS store.
    Opening,
    /// The OS store gave no keys, with its sentence.
    NoKeys(String),
    /// A take is out, answered when the next message arrives.
    Listening,
    /// The relay could not be reached or refused the take; the next node connection takes again.
    Unreached(String),
}

/// What the shell draws of the sync.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub inbox: Inbox,
    pub relay: String,
    pub name: String,
    pub me: Option<DeviceId>,
    pub members: Vec<Card>,
    pub unsent: Vec<String>,
    pub unwelcomed: Vec<String>,
    pub asking: Option<String>,
}

/// One put to one member: the device, and whether it carried a welcome.
type Put = (String, bool);

pub struct DeviceSync {
    shown: Shown,
    device: Option<Device>,
    relay: Rc<dyn Relay>,
    prefs: Entity<Slice<Prefs>>,
    acknowledged: Option<String>,
    taking: Option<Task<()>>,
    puts: u64,
    latest: BTreeMap<Put, u64>,
    missed: BTreeMap<Put, String>,
    _opening: Task<()>,
    _moved: Task<()>,
    followed: Vec<(WeakEntity<Session>, Subscription)>,
}

fn unreached_words(unreached: &Unreached) -> String {
    match unreached {
        Unreached::Network(said) | Unreached::Cut(said) => said.clone(),
        Unreached::Refused(status) => format!("The relay answered {status}."),
        Unreached::NoMessageId => "The relay answered without a message id.".to_string(),
    }
}

impl Shown {
    pub fn status(&self) -> (String, bool) {
        match &self.inbox {
            Inbox::Opening => ("Opening this device's sync keys.".to_string(), false),
            Inbox::NoKeys(said) => (said.clone(), true),
            Inbox::Listening => (format!("Listening on {}", host_of(&self.relay)), false),
            Inbox::Unreached(said) => (
                format!(
                    "Not reached: {}. It takes again when a network connects.",
                    said.trim_end_matches('.')
                ),
                true,
            ),
        }
    }

    pub fn not_sent(&self) -> Vec<String> {
        let mut said = Vec::new();
        if !self.unwelcomed.is_empty() {
            let again = match self.unwelcomed.len() {
                1 => "Approve its code here again.",
                _ => "Approve their codes here again.",
            };
            said.push(format!(
                "The welcome did not reach {}. {again}",
                listed_names(&self.unwelcomed)
            ));
        }
        let unsent: Vec<String> = self
            .unsent
            .iter()
            .filter(|name| !self.unwelcomed.contains(name))
            .cloned()
            .collect();
        if !unsent.is_empty() {
            said.push(format!(
                "Not sent to {}. Your next change carries everything to them.",
                listed_names(&unsent)
            ));
        }
        said
    }

    pub fn listed(name: &str) -> &str {
        match name.is_empty() {
            true => "Unnamed device",
            false => name,
        }
    }
}

fn listed_names(names: &[String]) -> String {
    let names: Vec<&str> = names.iter().map(|name| Shown::listed(name)).collect();
    names.join(", ")
}

fn host_of(relay: &str) -> &str {
    let bare = relay.split_once("://").map_or(relay, |(_, rest)| rest);
    bare.trim_end_matches('/')
}

impl DeviceSync {
    pub const NOT_A_CODE: &str = "That is not a code a new device shows.";

    pub fn relay_typed(typed: &str) -> String {
        let typed = typed.trim();
        match typed.is_empty() {
            true => kept::DEFAULT_RELAY.to_string(),
            false => typed.to_string(),
        }
    }

    pub fn new(
        prefs: Entity<Slice<Prefs>>,
        relay: Rc<dyn Relay>,
        keys: BoxFuture<'static, Result<DeviceKeys, KeyRefusal>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _opening = cx.spawn(async move |this, cx| {
            let keys = on_runtime(keys).await;
            let _ = this.update(cx, |this, cx| this.opened(keys, cx));
        });
        let moved = kept::moved_settings();
        let _moved = cx.spawn(async move |this, cx| {
            while let Ok((key, value)) = moved.recv().await {
                let noted = this.update(cx, |this, cx| this.noted(&key, value, cx));
                if noted.is_err() {
                    break;
                }
            }
        });
        let shown = Shown {
            inbox: Inbox::Opening,
            relay: kept::DEFAULT_RELAY.to_string(),
            name: String::new(),
            me: None,
            members: Vec::new(),
            unsent: Vec::new(),
            unwelcomed: Vec::new(),
            asking: None,
        };
        Self {
            shown,
            device: None,
            relay,
            prefs,
            acknowledged: None,
            taking: None,
            puts: 0,
            latest: BTreeMap::new(),
            missed: BTreeMap::new(),
            _opening,
            _moved,
            followed: Vec::new(),
        }
    }

    pub fn get(&self) -> &Shown {
        &self.shown
    }

    pub fn follow(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        self.followed
            .retain(|(session, _)| session.upgrade().is_some());
        let heard = cx.subscribe(session, |this, _, event: &SessionEvent, cx| {
            if let SessionEvent::Connected = event {
                this.reachable(cx);
            }
        });
        self.followed.push((session.downgrade(), heard));
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let Some(device) = &self.device else {
            return;
        };
        self.shown.me = Some(device.keys().device());
        self.shown.members = device.state().members.cards();
        self.shown.asking = device.asking().map(Asking::to_code);
        let missed = |welcome: bool| -> Vec<String> {
            let missed = self.missed.iter();
            let missed = missed.filter(move |((_, carried), _)| *carried == welcome);
            missed.map(|(_, name)| name.clone()).collect()
        };
        self.shown.unsent = missed(false);
        self.shown.unwelcomed = missed(true);
        cx.notify();
    }

    fn keep(&self) {
        let Some(device) = &self.device else {
            return;
        };
        kept::save_kept(&Kept {
            relay: self.shown.relay.clone(),
            name: self.shown.name.clone(),
            state: device.state().clone(),
            asking: device.asking().cloned(),
        });
    }

    fn opened(&mut self, keys: Result<DeviceKeys, KeyRefusal>, cx: &mut Context<Self>) {
        let keys = match keys {
            Ok(keys) => keys,
            Err(refused) => {
                self.shown.inbox = Inbox::NoKeys(refused.sentence());
                cx.notify();
                return;
            }
        };
        let me = keys.device();
        let kept = kept::load_kept().filter(|kept| kept.state.members.has(&me));
        let device = match kept {
            Some(kept) => {
                self.shown.relay = kept.relay;
                self.shown.name = kept.name;
                Device::new(keys, kept.state).still_asking(kept.asking)
            }
            None => {
                let card = keys.card(&self.shown.name, &self.shown.relay);
                Device::new(keys, State::founded(card))
            }
        };
        let mut device = device;
        for (key, value) in kept::following_values() {
            let _ = device.noted(&key, value);
        }
        self.device = Some(device);
        self.keep();
        self.show(cx);
        self.send_whole_state(cx);
        self.take(cx);
    }

    fn reachable(&mut self, cx: &mut Context<Self>) {
        let was_unreached = matches!(self.shown.inbox, Inbox::Unreached(_));
        if !was_unreached {
            return;
        }
        self.send_whole_state(cx);
        self.take(cx);
    }

    fn take(&mut self, cx: &mut Context<Self>) {
        let Some(device) = &self.device else {
            return;
        };
        let taking = self.relay.take(
            self.shown.relay.clone(),
            device_sync::relay::authorization(device.keys()),
            self.acknowledged.clone(),
        );
        self.shown.inbox = Inbox::Listening;
        cx.notify();
        self.taking = Some(cx.spawn(async move |this, cx| {
            let taken = on_runtime(taking).await;
            let _ = this.update(cx, |this, cx| this.took(taken, cx));
        }));
    }

    fn took(&mut self, taken: Result<Taken, Unreached>, cx: &mut Context<Self>) {
        let taken = match taken {
            Ok(taken) => taken,
            Err(Unreached::Cut(_)) => return self.take(cx),
            Err(unreached) => {
                self.shown.inbox = Inbox::Unreached(unreached_words(&unreached));
                self.taking = None;
                cx.notify();
                return;
            }
        };
        let Some(device) = &mut self.device else {
            return;
        };
        if let Took::Merged(merged) = device.took(&taken.sealed) {
            let settings_moved = !merged.settings.is_empty();
            if settings_moved {
                kept::write_following(&merged.settings);
                self.prefs
                    .update(cx, |prefs, cx| prefs.reload_following(cx));
            }
            self.keep();
            self.show(cx);
        }
        self.acknowledged = Some(taken.id);
        self.take(cx);
    }

    fn noted(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        let Some(device) = &mut self.device else {
            return;
        };
        let sending = device.noted(key, value);
        self.keep();
        if let Ok(Some(sending)) = sending {
            self.send(sending, cx);
        }
    }

    fn send_whole_state(&mut self, cx: &mut Context<Self>) {
        let Some(device) = &self.device else {
            return;
        };
        if let Ok(Some(sending)) = device.whole_state() {
            self.send(sending, cx);
        }
    }

    pub fn ask(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(device) = &mut self.device else {
            return;
        };
        device.ask(&name, &self.shown.relay);
        self.shown.name = name;
        self.keep();
        self.show(cx);
    }

    pub fn stop_asking(&mut self, cx: &mut Context<Self>) {
        let Some(device) = &mut self.device else {
            return;
        };
        device.stop_asking();
        self.keep();
        self.show(cx);
    }

    pub fn approve(&mut self, code: &str, cx: &mut Context<Self>) -> bool {
        let Some(asking) = Asking::from_code(code) else {
            return false;
        };
        let Some(device) = &mut self.device else {
            return false;
        };
        let Ok(sendings) = device.approve(asking) else {
            return false;
        };
        self.keep();
        self.show(cx);
        for sending in sendings {
            self.send(sending, cx);
        }
        true
    }

    pub fn remove(&mut self, removed: &DeviceId, cx: &mut Context<Self>) {
        let Some(device) = &mut self.device else {
            return;
        };
        let sending = device.remove(removed);
        self.missed.retain(|(device, _), _| *device != removed.0);
        self.keep();
        self.show(cx);
        if let Ok(Some(sending)) = sending {
            self.send(sending, cx);
        }
    }

    pub fn move_to(&mut self, name: String, relay: String, cx: &mut Context<Self>) {
        let Some(device) = &mut self.device else {
            return;
        };
        let relay_moves = relay != self.shown.relay;
        let sending = device.move_to(&name, &relay);
        self.shown.name = name;
        self.shown.relay = relay;
        self.keep();
        self.show(cx);
        if let Ok(Some(sending)) = sending {
            self.send(sending, cx);
        }
        if relay_moves {
            self.acknowledged = None;
            self.take(cx);
        }
    }

    fn send(&mut self, sending: Sending, cx: &mut Context<Self>) {
        for card in sending.to {
            self.puts += 1;
            let (put, at) = ((card.device.0.clone(), sending.welcome), self.puts);
            self.latest.insert(put.clone(), at);
            let name = card.name.clone();
            let putting = self.relay.put(card, sending.sealed.clone());
            cx.spawn(async move |this, cx| {
                let landed = on_runtime(putting).await.is_ok();
                let _ = this.update(cx, |this, cx| this.put(put, at, name, landed, cx));
            })
            .detach();
        }
    }

    fn put(&mut self, put: Put, at: u64, name: String, landed: bool, cx: &mut Context<Self>) {
        let is_latest = self.latest.get(&put) == Some(&at);
        let still_a_member = self
            .device
            .as_ref()
            .is_some_and(|device| device.state().members.has(&DeviceId(put.0.clone())));
        if !is_latest || !still_a_member {
            return;
        }
        match landed {
            true => self.missed.remove(&put),
            false => self.missed.insert(put, name),
        };
        self.show(cx);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use futures::FutureExt as _;
    use futures::channel::oneshot;
    use gpui_kit::{AppContext as _, TestAppContext};
    use serde_json::json;

    use super::*;
    use crate::backend::{self, Appearance};

    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn shown(inbox: Inbox) -> Shown {
        Shown {
            inbox,
            relay: "https://sync.ducktape.industries/".to_string(),
            name: String::new(),
            me: None,
            members: Vec::new(),
            unsent: Vec::new(),
            unwelcomed: Vec::new(),
            asking: None,
        }
    }

    #[test]
    fn the_status_line_names_the_relay_listened_on_and_why_a_take_did_not_land() {
        assert_eq!(
            shown(Inbox::Listening).status(),
            ("Listening on sync.ducktape.industries".to_string(), false)
        );
        assert_eq!(
            shown(Inbox::Unreached("connection refused".to_string())).status(),
            (
                "Not reached: connection refused. It takes again when a network connects."
                    .to_string(),
                true
            )
        );
        assert_eq!(
            shown(Inbox::Unreached("The relay answered 503.".to_string()))
                .status()
                .0,
            "Not reached: The relay answered 503. It takes again when a network connects."
        );
        assert_eq!(
            shown(Inbox::NoKeys("No key store.".to_string())).status(),
            ("No key store.".to_string(), true)
        );
    }

    #[test]
    fn a_send_that_missed_names_its_devices_and_an_empty_relay_is_the_default() {
        let mut missed = shown(Inbox::Listening);
        assert!(missed.not_sent().is_empty());
        missed.unsent = vec!["iPhone".to_string(), String::new(), "Pad".to_string()];
        missed.unwelcomed = vec!["Pad".to_string()];
        assert_eq!(
            missed.not_sent(),
            vec![
                "The welcome did not reach Pad. Approve its code here again.".to_string(),
                "Not sent to iPhone, Unnamed device. Your next change carries everything to them."
                    .to_string(),
            ]
        );
        assert_eq!(DeviceSync::relay_typed("  "), kept::DEFAULT_RELAY);
        assert_eq!(
            DeviceSync::relay_typed(" https://relay.example "),
            "https://relay.example"
        );
    }

    type Answer<T> = oneshot::Receiver<Result<T, Unreached>>;

    #[derive(Default)]
    struct Scripted {
        puts: RefCell<Vec<(Card, Vec<u8>)>>,
        put_answers: RefCell<VecDeque<Answer<()>>>,
        acknowledged: RefCell<Vec<Option<String>>>,
        answers: RefCell<VecDeque<Answer<Taken>>>,
    }

    fn answered<T: Send + 'static>(answer: Answer<T>) -> BoxFuture<'static, Result<T, Unreached>> {
        answer
            .map(|answer| answer.unwrap_or_else(|_| Err(Unreached::Network("dropped".to_string()))))
            .boxed()
    }

    impl Relay for Scripted {
        fn put(&self, to: Card, sealed: Vec<u8>) -> BoxFuture<'static, Result<(), Unreached>> {
            self.puts.borrow_mut().push((to, sealed));
            match self.put_answers.borrow_mut().pop_front() {
                Some(answer) => answered(answer),
                None => futures::future::ready(Ok(())).boxed(),
            }
        }

        fn take(
            &self,
            _relay: String,
            _authorization: String,
            acknowledged: Option<String>,
        ) -> BoxFuture<'static, Result<Taken, Unreached>> {
            self.acknowledged.borrow_mut().push(acknowledged);
            match self.answers.borrow_mut().pop_front() {
                Some(answer) => answered(answer),
                None => futures::future::pending().boxed(),
            }
        }
    }

    fn kept_with_both(here: &DeviceKeys, there: &DeviceKeys) -> State {
        let here_card = here.card("Mac", "https://relay-here");
        let there_card = there.card("Phone", "https://relay-there");
        let mut state = State::founded(here_card.clone());
        state.set_card(&here_card.device, there_card);
        kept::save_kept(&Kept {
            relay: "https://relay-here".to_string(),
            name: "Mac".to_string(),
            state: state.clone(),
            asking: None,
        });
        state
    }

    fn started(
        cx: &mut TestAppContext,
        relay: Rc<Scripted>,
        keys: DeviceKeys,
    ) -> (Entity<DeviceSync>, Entity<Slice<Prefs>>) {
        cx.executor().allow_parking();
        while kept::moved_settings().try_recv().is_ok() {}
        let started = cx.update(|cx| {
            gpui_kit::init(cx);
            let prefs = cx.new(|_| Slice::new(Prefs::load()));
            let keys = futures::future::ready(Ok(keys)).boxed();
            let sync = cx.new(|cx| DeviceSync::new(prefs.clone(), relay, keys, cx));
            (sync, prefs)
        });
        cx.run_until_parked();
        started
    }

    #[gpui_kit::test]
    fn a_following_setting_saved_here_goes_sealed_to_the_other_device(cx: &mut TestAppContext) {
        let (here, there) = (DeviceKeys::generate(), DeviceKeys::generate());
        let state = kept_with_both(&here, &there);
        let relay = Rc::new(Scripted::default());
        let (_sync, _prefs) = started(cx, relay.clone(), here);
        relay.puts.borrow_mut().clear();

        backend::save_appearance(Appearance::Dark);
        cx.run_until_parked();
        let puts = relay.puts.borrow();
        assert_eq!(puts.len(), 1, "one message for the one other device");
        assert_eq!(puts[0].0.relay, "https://relay-there");
        let mut there_device = Device::new(there, state);
        assert!(matches!(there_device.took(&puts[0].1), Took::Merged(_)));
        assert_eq!(
            there_device.state().settings["appearance"].value,
            json!("dark")
        );
    }

    #[gpui_kit::test]
    fn a_setting_taken_here_lands_in_the_prefs_and_the_next_take_acknowledges_it(
        cx: &mut TestAppContext,
    ) {
        let (here, there) = (DeviceKeys::generate(), DeviceKeys::generate());
        let state = kept_with_both(&here, &there);
        let relay = Rc::new(Scripted::default());
        let (answer, answered) = oneshot::channel();
        relay.answers.borrow_mut().push_back(answered);
        let (sync, prefs) = started(cx, relay.clone(), here);

        let mut there_device = Device::new(there, state);
        there_device.noted("motion", json!(false)).unwrap();
        let sending = there_device
            .noted("appearance", json!("light"))
            .unwrap()
            .unwrap();
        let _ = answer.send(Ok(Taken {
            id: ID.to_string(),
            sealed: sending.sealed,
        }));
        cx.run_until_parked();
        assert_eq!(backend::load_appearance(), Appearance::Light);
        assert_eq!(
            prefs.read_with(cx, |prefs, _| prefs.get().appearance),
            Appearance::Light
        );
        assert_eq!(
            *relay.acknowledged.borrow(),
            vec![None, Some(ID.to_string())]
        );
        assert_eq!(
            sync.read_with(cx, |sync, _| sync.get().inbox.clone()),
            Inbox::Listening
        );
        relay.puts.borrow_mut().clear();
        cx.run_until_parked();
        assert!(
            relay.puts.borrow().is_empty(),
            "the value written back was sent again"
        );
    }

    fn alone(name: &str, relay: &str) -> Device {
        let keys = DeviceKeys::generate();
        let card = keys.card(name, relay);
        Device::new(keys, State::founded(card))
    }

    #[gpui_kit::test]
    fn an_approved_code_sends_the_welcome_to_the_asking_devices_relay(cx: &mut TestAppContext) {
        let relay = Rc::new(Scripted::default());
        let (sync, _prefs) = started(cx, relay.clone(), DeviceKeys::generate());
        let mut there = alone("Phone", "https://relay-there");
        let code = there.ask("Phone", "https://relay-there").to_code();
        assert!(!sync.update(cx, |sync, cx| sync.approve("not a code", cx)));
        assert!(sync.update(cx, |sync, cx| sync.approve(&code, cx)));
        cx.run_until_parked();
        let puts = relay.puts.borrow();
        assert_eq!(puts.len(), 1, "the welcome, and no one else to tell");
        assert_eq!(puts[0].0.relay, "https://relay-there");
        assert!(matches!(there.took(&puts[0].1), Took::Merged(_)));
        assert_eq!(sync.read_with(cx, |sync, _| sync.get().members.len()), 2);
    }

    #[gpui_kit::test]
    fn a_welcome_in_flight_outlives_the_next_send_and_is_named_until_one_lands(
        cx: &mut TestAppContext,
    ) {
        let relay = Rc::new(Scripted::default());
        let (welcome_put, welcome_answered) = oneshot::channel();
        relay.put_answers.borrow_mut().push_back(welcome_answered);
        let (sync, _prefs) = started(cx, relay.clone(), DeviceKeys::generate());
        let mut there = alone("Phone", "https://relay-there");
        let code = there.ask("Phone", "https://relay-there").to_code();
        assert!(sync.update(cx, |sync, cx| sync.approve(&code, cx)));
        let other = match backend::load_appearance() {
            Appearance::Dark => Appearance::Light,
            _ => Appearance::Dark,
        };
        backend::save_appearance(other);
        cx.run_until_parked();
        assert_eq!(relay.puts.borrow().len(), 2, "the welcome, then the state");

        let _ = welcome_put.send(Err(Unreached::Network("down".to_string())));
        cx.run_until_parked();
        let shown = sync.read_with(cx, |sync, _| sync.get().clone());
        assert_eq!(shown.unwelcomed, vec!["Phone".to_string()]);
        assert_eq!(
            shown.not_sent(),
            vec!["The welcome did not reach Phone. Approve its code here again.".to_string()]
        );

        assert!(sync.update(cx, |sync, cx| sync.approve(&code, cx)));
        cx.run_until_parked();
        assert!(sync.read_with(cx, |sync, _| sync.get().not_sent().is_empty()));
    }

    #[gpui_kit::test]
    fn a_device_that_asked_takes_the_welcome_and_its_prefs_follow(cx: &mut TestAppContext) {
        let relay = Rc::new(Scripted::default());
        let (answer, answered) = oneshot::channel();
        relay.answers.borrow_mut().push_back(answered);
        let (sync, prefs) = started(cx, relay.clone(), DeviceKeys::generate());
        sync.update(cx, |sync, cx| sync.ask("Phone".to_string(), cx));
        let code = sync
            .read_with(cx, |sync, _| sync.get().asking.clone())
            .unwrap();

        let mut there = alone("Mac", "https://relay-there");
        there.noted("appearance", json!("dark")).unwrap();
        let sending = there.approve(Asking::from_code(&code).unwrap()).unwrap();
        let welcome = sending[0].sealed.clone();
        let _ = answer.send(Ok(Taken {
            id: ID.to_string(),
            sealed: welcome,
        }));
        cx.run_until_parked();
        assert_eq!(backend::load_appearance(), Appearance::Dark);
        assert_eq!(
            prefs.read_with(cx, |prefs, _| prefs.get().appearance),
            Appearance::Dark
        );
        let shown = sync.read_with(cx, |sync, _| sync.get().clone());
        assert_eq!(shown.asking, None);
        assert_eq!(shown.members.len(), 2);
    }

    #[gpui_kit::test]
    fn a_code_shown_before_a_restart_is_still_shown_and_still_taken(cx: &mut TestAppContext) {
        let keys = DeviceKeys::generate();
        let kept_keys = DeviceKeys::from_kept_bytes(&keys.to_kept_bytes()).unwrap();
        let first = Rc::new(Scripted::default());
        let (sync, _prefs) = started(cx, first, keys);
        sync.update(cx, |sync, cx| sync.ask("Phone".to_string(), cx));
        let code = sync
            .read_with(cx, |sync, _| sync.get().asking.clone())
            .unwrap();

        let relay = Rc::new(Scripted::default());
        let (answer, answered) = oneshot::channel();
        relay.answers.borrow_mut().push_back(answered);
        let (restarted, _prefs) = started(cx, relay, kept_keys);
        assert_eq!(
            restarted.read_with(cx, |sync, _| sync.get().asking.clone()),
            Some(code.clone())
        );
        let mut there = alone("Mac", "https://relay-there");
        let sending = there.approve(Asking::from_code(&code).unwrap()).unwrap();
        let _ = answer.send(Ok(Taken {
            id: ID.to_string(),
            sealed: sending[0].sealed.clone(),
        }));
        cx.run_until_parked();
        let shown = restarted.read_with(cx, |sync, _| sync.get().clone());
        assert_eq!(shown.asking, None);
        assert_eq!(shown.members.len(), 2);
    }

    #[gpui_kit::test]
    fn a_held_take_the_connection_cut_takes_again_at_once(cx: &mut TestAppContext) {
        let (here, there) = (DeviceKeys::generate(), DeviceKeys::generate());
        kept_with_both(&here, &there);
        let relay = Rc::new(Scripted::default());
        let (answer, answered) = oneshot::channel();
        relay.answers.borrow_mut().push_back(answered);
        let (sync, _prefs) = started(cx, relay.clone(), here);

        let _ = answer.send(Err(Unreached::Cut("connection closed".to_string())));
        cx.run_until_parked();
        assert_eq!(relay.acknowledged.borrow().len(), 2);
        assert_eq!(
            sync.read_with(cx, |sync, _| sync.get().inbox.clone()),
            Inbox::Listening
        );
    }

    #[gpui_kit::test]
    fn a_take_that_could_not_connect_takes_again_when_a_node_answers(cx: &mut TestAppContext) {
        let (here, there) = (DeviceKeys::generate(), DeviceKeys::generate());
        kept_with_both(&here, &there);
        let relay = Rc::new(Scripted::default());
        let (answer, answered) = oneshot::channel();
        relay.answers.borrow_mut().push_back(answered);
        let (sync, _prefs) = started(cx, relay.clone(), here);

        let _ = answer.send(Err(Unreached::Network("down".to_string())));
        cx.run_until_parked();
        assert_eq!(
            sync.read_with(cx, |sync, _| sync.get().inbox.clone()),
            Inbox::Unreached("down".to_string())
        );
        assert_eq!(relay.acknowledged.borrow().len(), 1);

        relay.puts.borrow_mut().clear();
        sync.update(cx, |sync, cx| sync.reachable(cx));
        cx.run_until_parked();
        assert_eq!(relay.acknowledged.borrow().len(), 2);
        assert_eq!(
            relay.puts.borrow().len(),
            1,
            "the whole state went to the other device again"
        );
        assert_eq!(
            sync.read_with(cx, |sync, _| sync.get().inbox.clone()),
            Inbox::Listening
        );
    }

    #[gpui_kit::test]
    fn renaming_to_the_same_name_and_relay_sends_and_takes_nothing(cx: &mut TestAppContext) {
        let (here, there) = (DeviceKeys::generate(), DeviceKeys::generate());
        kept_with_both(&here, &there);
        let relay = Rc::new(Scripted::default());
        let (sync, _prefs) = started(cx, relay.clone(), here);
        relay.puts.borrow_mut().clear();
        sync.update(cx, |sync, cx| {
            sync.move_to("Mac".to_string(), "https://relay-here".to_string(), cx)
        });
        cx.run_until_parked();
        assert!(relay.puts.borrow().is_empty());
        assert_eq!(relay.acknowledged.borrow().len(), 1);
    }
}
