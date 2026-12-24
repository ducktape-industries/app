//! The way to a node other than its address: a stream the shell opens to the node for its base in this
//! process, and which of the two the base takes now, settled by racing one status read, which the address
//! wins only as the node the way leads to. Each socket races anew as it opens and as it ends, the session
//! before it asks what the node serves.
use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use tokio::io::{AsyncRead, AsyncWrite};

pub trait Carried: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Carried for T {}

pub type Opened = Pin<Box<dyn Future<Output = io::Result<Box<dyn Carried>>> + Send>>;

pub trait Opener: Send + Sync {
    fn open(&self) -> Opened;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Undecided,
    Address,
    Way,
}

#[derive(Clone)]
pub(crate) struct Held {
    pub(crate) opener: Arc<dyn Opener>,
    pub(crate) node: [u8; 32],
    route: Arc<Mutex<Route>>,
}

impl Held {
    pub(crate) fn route(&self) -> Route {
        *self.route.lock().expect("a route lock is never poisoned")
    }

    pub(crate) fn took(&self, route: Route) {
        *self.route.lock().expect("a route lock is never poisoned") = route;
    }

    pub(crate) fn unsettle(&self) {
        self.took(Route::Undecided);
    }

    pub(crate) fn same(&self, other: &Held) -> bool {
        Arc::ptr_eq(&self.route, &other.route)
    }
}

fn held() -> &'static Mutex<HashMap<String, Held>> {
    static HELD: OnceLock<Mutex<HashMap<String, Held>>> = OnceLock::new();
    HELD.get_or_init(Mutex::default)
}

pub fn hold(base: &str, opener: Arc<dyn Opener>, node: [u8; 32]) {
    let way = Held {
        opener,
        node,
        route: Arc::new(Mutex::new(Route::Undecided)),
    };
    held()
        .lock()
        .expect("the ways lock is never poisoned")
        .insert(base.trim_end_matches('/').to_owned(), way);
}

pub fn release(base: &str, opener: &Arc<dyn Opener>) {
    let mut held = held().lock().expect("the ways lock is never poisoned");
    let base = base.trim_end_matches('/');
    let held_by_this_opener = held
        .get(base)
        .is_some_and(|way| Arc::ptr_eq(&way.opener, opener));
    if held_by_this_opener {
        held.remove(base);
    }
}

pub fn let_go(base: &str) {
    held()
        .lock()
        .expect("the ways lock is never poisoned")
        .remove(base.trim_end_matches('/'));
}

pub(crate) fn of(base: &str) -> Option<Held> {
    held()
        .lock()
        .expect("the ways lock is never poisoned")
        .get(base.trim_end_matches('/'))
        .cloned()
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) mod tests;
