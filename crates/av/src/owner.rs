//! One owner a device kind: a piece or a call leases a device, and the owner keeps one session
//! thread for each device some lease names, which opens it, gives it to every lease of it, and
//! closes it once its last lease goes, before it opens that device again. A device the system
//! paused is one a new lease asks for anew: it is told nothing of the pause, and the session thread
//! opens the device again for it.
use ducktape_locale::Phrase;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::feed::{Lease, Status};

pub(crate) trait Sink: Send + Sync {
    fn told(&self, status: &Status, device: &Phrase);
}

pub(crate) type Serve<S> = fn(&'static Owner<S>, &Option<String>) -> Option<Status>;

pub(crate) struct Owner<S: ?Sized + 'static> {
    thread: &'static str,
    serve: Serve<S>,
    state: Mutex<State<S>>,
}

struct State<S: ?Sized> {
    next: u64,
    held: Vec<Held<S>>,
    sessions: Vec<Session>,
}

struct Session {
    device: Option<String>,
    told: Option<(Status, Phrase)>,
    wake: Option<Box<dyn Fn() + Send>>,
    asked_again: bool,
}

struct Held<S: ?Sized> {
    id: u64,
    device: Option<String>,
    sink: Arc<S>,
    ended: bool,
}

impl<S: ?Sized> State<S> {
    fn wants(&self, device: &Option<String>) -> bool {
        self.held
            .iter()
            .any(|held| !held.ended && held.device == *device)
    }

    fn session(&mut self, device: &Option<String>) -> Option<&mut Session> {
        self.sessions
            .iter_mut()
            .find(|session| session.device == *device)
    }

    fn woken(&mut self, device: &Option<String>) {
        if let Some(wake) = self
            .session(device)
            .and_then(|session| session.wake.as_ref())
        {
            wake();
        }
    }
}

impl<S: ?Sized + Sink + 'static> Owner<S> {
    pub(crate) const fn new(thread: &'static str, serve: Serve<S>) -> Self {
        Self {
            thread,
            serve,
            state: Mutex::new(State {
                next: 0,
                held: Vec::new(),
                sessions: Vec::new(),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State<S>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn lease(&'static self, device: Option<String>, sink: Arc<S>) -> Arc<Lease> {
        let mut state = self.state();
        let id = state.next;
        state.next += 1;
        let open = state.session(&device).is_some();
        if let Some(session) = state.session(&device) {
            match &session.told {
                Some((Status::Paused(_), _)) => session.asked_again = true,
                Some((status, name)) => sink.told(status, name),
                None => {}
            }
        }
        state.held.push(Held {
            id,
            device: device.clone(),
            sink,
            ended: false,
        });
        match open {
            true => state.woken(&device),
            false => self.start(&mut state, device),
        }
        drop(state);
        Lease::new(move || self.unlease(id))
    }

    fn start(&'static self, state: &mut State<S>, device: Option<String>) {
        state.sessions.push(Session {
            device: device.clone(),
            told: None,
            wake: None,
            asked_again: false,
        });
        let served = device.clone();
        let spawned = std::thread::Builder::new()
            .name(self.thread.into())
            .spawn(move || self.run(served));
        if let Err(error) = spawned {
            state.sessions.retain(|session| session.device != device);
            let failed = Status::failed(&error);
            for held in state
                .held
                .iter_mut()
                .filter(|held| !held.ended && held.device == device)
            {
                held.ended = true;
                held.sink.told(&failed, &Phrase::default());
            }
        }
    }

    fn unlease(&self, id: u64) {
        let mut state = self.state();
        let Some(at) = state.held.iter().position(|held| held.id == id) else {
            return;
        };
        let device = state.held.remove(at).device;
        state.woken(&device);
    }

    fn run(&'static self, device: Option<String>) {
        loop {
            let ended = (self.serve)(self, &device);
            if !self.closed(&device, ended) {
                return;
            }
        }
    }

    fn closed(&self, device: &Option<String>, ended: Option<Status>) -> bool {
        let mut state = self.state();
        let named = state
            .session(device)
            .and_then(|session| session.told.take())
            .map(|(_, name)| name)
            .unwrap_or_default();
        if let Some(status) = ended {
            for held in state
                .held
                .iter_mut()
                .filter(|held| !held.ended && held.device == *device)
            {
                held.ended = true;
                held.sink.told(&status, &named);
            }
        }
        if state.wants(device) {
            if let Some(session) = state.session(device) {
                session.wake = None;
                session.asked_again = false;
            }
            return true;
        }
        state.sessions.retain(|session| session.device != *device);
        false
    }

    pub(crate) fn wants(&self, device: &Option<String>) -> bool {
        self.state().wants(device)
    }

    pub(crate) fn asked_again(&self, device: &Option<String>) -> bool {
        self.state()
            .session(device)
            .is_some_and(|session| std::mem::take(&mut session.asked_again))
    }

    pub(crate) fn sinks(&self, device: &Option<String>) -> Vec<Arc<S>> {
        self.state()
            .held
            .iter()
            .rev()
            .filter(|held| !held.ended && held.device == *device)
            .map(|held| held.sink.clone())
            .collect()
    }

    pub(crate) fn on_change(&self, device: &Option<String>, wake: impl Fn() + Send + 'static) {
        if let Some(session) = self.state().session(device) {
            session.wake = Some(Box::new(wake));
        }
    }

    pub(crate) fn set_status(&self, device: &Option<String>, status: Status) {
        self.tell(device, |told| told.0 = status);
    }

    pub(crate) fn set_device(&self, device: &Option<String>, name: Phrase) {
        self.tell(device, |told| told.1 = name);
    }

    fn tell(&self, device: &Option<String>, change: impl FnOnce(&mut (Status, Phrase))) {
        let mut state = self.state();
        let State { held, sessions, .. } = &mut *state;
        let Some(session) = sessions
            .iter_mut()
            .find(|session| session.device == *device)
        else {
            return;
        };
        let told = session.told.get_or_insert_with(Default::default);
        change(told);
        for held in held
            .iter()
            .filter(|held| !held.ended && held.device == *device)
        {
            held.sink.told(&told.0, &told.1);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn leased(&self, device: &str) -> usize {
        self.state()
            .held
            .iter()
            .filter(|held| held.device.as_deref() == Some(device))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    type News = (Status, Phrase);

    struct Seen(mpsc::Sender<News>);

    impl Sink for Seen {
        fn told(&self, status: &Status, device: &Phrase) {
            let _ = self.0.send((status.clone(), device.clone()));
        }
    }

    fn seen() -> (Arc<Seen>, mpsc::Receiver<News>) {
        let (tell, told) = mpsc::channel();
        (Arc::new(Seen(tell)), told)
    }

    static EVENTS: Mutex<Option<mpsc::Sender<String>>> = Mutex::new(None);
    static OWNER: Owner<Seen> = Owner::new("test-device", serve);

    fn said(event: String) {
        if let Some(events) = &*EVENTS.lock().unwrap() {
            let _ = events.send(event);
        }
    }

    fn serve(owner: &'static Owner<Seen>, device: &Option<String>) -> Option<Status> {
        let name = device.clone().unwrap_or_default();
        if name == "missing" {
            said("missing".into());
            return Some(Status::NoDevice);
        }
        let (changed, change) = mpsc::channel();
        owner.on_change(device, move || {
            let _ = changed.send(());
        });
        owner.set_device(device, Phrase::as_is(name.clone()));
        owner.set_status(device, Status::Live);
        said(format!("open {name}"));
        while owner.wants(device) {
            let _ = change.recv();
        }
        said(format!("close {name}"));
        None
    }

    #[test]
    fn each_leased_device_opens_once_beside_the_others_and_closes_after_its_last_lease() {
        let (events, heard) = mpsc::channel();
        *EVENTS.lock().unwrap() = Some(events);
        let next = || {
            heard
                .recv_timeout(Duration::from_secs(30))
                .expect("an event")
        };
        let live = |name: &'static str| Some((Status::Live, Phrase::as_is(name)));
        let last = |told: &mpsc::Receiver<News>| told.try_iter().last();
        let ((first, told_first), (second, told_second)) = (seen(), seen());
        let (other, told_other) = seen();
        let a = Some("a".to_string());
        let first_lease = OWNER.lease(a.clone(), first.clone());
        assert_eq!(next(), "open a");
        let second_lease = OWNER.lease(a.clone(), second.clone());
        assert_eq!(
            last(&told_second),
            live("a"),
            "a lease joining an open device is told it"
        );
        let other_lease = OWNER.lease(Some("b".into()), other.clone());
        assert_eq!(next(), "open b", "another device opens beside the first");
        assert_eq!(last(&told_other), live("b"));
        assert_eq!(last(&told_first), live("a"));
        assert_eq!(OWNER.sinks(&a).len(), 2);
        drop(other_lease);
        assert_eq!(next(), "close b");
        drop(first_lease);
        drop(second_lease);
        assert_eq!(next(), "close a");
        let again = OWNER.lease(a.clone(), first.clone());
        assert_eq!(next(), "open a", "a device closed opens again");
        drop(again);
        assert_eq!(next(), "close a");
        assert_eq!(OWNER.leased("a") + OWNER.leased("b"), 0);

        let (missing, told_missing) = seen();
        let missing_lease = OWNER.lease(Some("missing".into()), missing);
        assert_eq!(next(), "missing");
        let ended = told_missing.recv().map(|(status, _)| status);
        assert_eq!(ended, Ok(Status::NoDevice));
        let again = OWNER.lease(Some("b".into()), other.clone());
        assert_eq!(next(), "open b");
        drop(again);
        assert_eq!(next(), "close b");
        assert_eq!(OWNER.leased("missing"), 1);
        drop(missing_lease);
        assert_eq!(OWNER.leased("missing"), 0);
    }

    static PAUSED: Owner<Seen> = Owner::new("test-paused", paused);

    fn paused(owner: &'static Owner<Seen>, device: &Option<String>) -> Option<Status> {
        let (changed, change) = mpsc::channel();
        owner.on_change(device, move || {
            let _ = changed.send(());
        });
        owner.set_status(device, Status::Paused(Phrase::as_is("hot")));
        while owner.wants(device) {
            let _ = change.recv();
            if owner.asked_again(device) {
                owner.set_status(device, Status::Live);
            }
        }
        None
    }

    #[test]
    fn a_lease_of_a_paused_device_asks_for_it_anew_and_is_told_no_pause() {
        let ((first, told_first), (second, told_second)) = (seen(), seen());
        let first_lease = PAUSED.lease(None, first);
        let status = |told: &mpsc::Receiver<News>| {
            let news = told.recv_timeout(Duration::from_secs(30));
            news.expect("news").0
        };
        assert_eq!(status(&told_first), Status::Paused(Phrase::as_is("hot")));
        let second_lease = PAUSED.lease(None, second);
        assert_eq!(status(&told_second), Status::Live);
        assert_eq!(status(&told_first), Status::Live);
        assert!(!PAUSED.asked_again(&None), "asked for once");
        drop((first_lease, second_lease));
    }
}
