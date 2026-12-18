//! The way to a node other than its address: a Unix socket the shell holds for the node's base, carried
//! over halo, and which of the two the base takes now, settled by racing one status read. A way is let
//! go only by the socket that holds it, and takes effect on the base's next request.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Undecided,
    Address,
    Way,
}

#[derive(Clone)]
pub(crate) struct Held {
    pub(crate) socket: PathBuf,
    route: Arc<Mutex<Route>>,
}

impl Held {
    pub(crate) fn route(&self) -> Route {
        *self.route.lock().expect("a route lock is never poisoned")
    }

    pub(crate) fn took(&self, route: Route) {
        *self.route.lock().expect("a route lock is never poisoned") = route;
    }

    pub(crate) fn same(&self, other: &Held) -> bool {
        Arc::ptr_eq(&self.route, &other.route)
    }
}

fn held() -> &'static Mutex<HashMap<String, Held>> {
    static HELD: OnceLock<Mutex<HashMap<String, Held>>> = OnceLock::new();
    HELD.get_or_init(Mutex::default)
}

pub fn hold(base: &str, socket: PathBuf) {
    let way = Held {
        socket,
        route: Arc::new(Mutex::new(Route::Undecided)),
    };
    held()
        .lock()
        .expect("the ways lock is never poisoned")
        .insert(base.trim_end_matches('/').to_owned(), way);
}

pub fn release(base: &str, socket: &Path) {
    let mut held = held().lock().expect("the ways lock is never poisoned");
    let base = base.trim_end_matches('/');
    if held.get(base).is_some_and(|way| way.socket == socket) {
        held.remove(base);
    }
}

pub(crate) fn of(base: &str) -> Option<Held> {
    held()
        .lock()
        .expect("the ways lock is never poisoned")
        .get(base.trim_end_matches('/'))
        .cloned()
}

#[cfg(test)]
mod tests;
