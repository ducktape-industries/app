//! What a base leads to beside the address it names: a stream the shell opens to its node in this process,
//! and where that node answers now, for one of this computer, as its home says. Which of the two it takes is
//! settled by racing one status read, anew with each socket: the address wins only as the way's own node.
use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use tokio::io::{AsyncRead, AsyncWrite};

use crate::endpoint::is_on_this_computer;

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

type Homes = Mutex<HashMap<[u8; 32], String>>;

fn homes() -> &'static Homes {
    static HOMES: OnceLock<Homes> = OnceLock::new();
    HOMES.get_or_init(Mutex::default)
}

/// `node`, one of this computer, answers at `address`, as its home says of its run.
pub fn answers_at(node: [u8; 32], address: String) {
    homes()
        .lock()
        .expect("the homes lock is never poisoned")
        .insert(node, address);
}

/// Where the node of this computer known by `base` said it answers.
pub(crate) fn address_of(base: &str) -> Option<String> {
    let way = of(base).filter(|_| is_on_this_computer(base))?;
    homes()
        .lock()
        .expect("the homes lock is never poisoned")
        .get(&way.node)
        .cloned()
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) mod tests;
