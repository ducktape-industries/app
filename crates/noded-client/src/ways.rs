//! The ways this process has to nodes beside their addresses: one a base, opened by the shell over this device's
//! link to that node. Which of the two carries a base is its [`Route`]: a way does from when its link stands and the
//! node has answered over it until that link falls (`crate::net::takes_over`), and until then whichever answers
//! first.
use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;

use crate::endpoint::{has_address, is_on_this_computer};
use crate::wire::{Status, StatusHead};

pub trait Carried: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Carried for T {}

pub type Opened = Pin<Box<dyn Future<Output = io::Result<Box<dyn Carried>>> + Send>>;

pub type Links = Pin<Box<dyn Future<Output = ()> + Send>>;

pub trait Opener: Send + Sync {
    fn open(&self) -> Opened;

    /// With `stands`, resolves once the link its streams open over stands. Without, resolves once the link that stands
    /// as this is called is gone, though another may stand in its place before anybody looks; at once where none stands.
    fn links(&self, stands: bool) -> Links;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Undecided,
    Address,
    Way,
}

/// What answers at the address a base names, where it is what the base leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The base names no address.
    Nowhere,
    Node([u8; 32]),
    /// Any node of the network whose first block has this digest. `node` answered there last.
    Network {
        genesis: [u8; 32],
        node: Option<[u8; 32]>,
    },
}

impl At {
    pub(crate) fn is(&self, status: &[u8]) -> bool {
        match self {
            At::Nowhere => false,
            At::Node(node) => StatusHead::of(status).is_some_and(|head| head.identity == node),
            At::Network { genesis, .. } => {
                abi::decode::<Status>(status).is_ok_and(|status| status.genesis == *genesis)
            }
        }
    }

    fn node(&self) -> Option<[u8; 32]> {
        match self {
            At::Nowhere => None,
            At::Node(node) => Some(*node),
            At::Network { node, .. } => *node,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Held {
    pub(crate) opener: Arc<dyn Opener>,
    pub(crate) at: At,
    route: Arc<watch::Sender<Route>>,
}

impl Held {
    pub(crate) fn route(&self) -> Route {
        *self.route.borrow()
    }

    pub(crate) fn took(&self, route: Route) {
        self.route.send_replace(route);
    }

    /// Has the next request settle the route anew, unless another than `route` was taken since.
    pub(crate) fn doubts(&self, route: Route) {
        self.route.send_if_modified(|taken| {
            let is_doubted = *taken == route;
            if is_doubted {
                *taken = Route::Undecided;
            }
            is_doubted
        });
    }

    pub(crate) async fn taken(&self, route: Route) {
        let mut taken = self.route.subscribe();
        let _ = taken.wait_for(|taken| *taken == route).await;
    }

    pub(crate) fn same(&self, other: &Held) -> bool {
        Arc::ptr_eq(&self.route, &other.route)
    }
}

type Ways = watch::Sender<HashMap<String, Held>>;

fn held() -> &'static Ways {
    static HELD: OnceLock<Ways> = OnceLock::new();
    HELD.get_or_init(Ways::default)
}

/// A node of this computer stays at its address, which nothing stands before.
pub fn hold(base: &str, opener: Arc<dyn Opener>, at: At) {
    let base = base.trim_end_matches('/').to_owned();
    let way = Held {
        opener,
        at,
        route: Arc::new(watch::Sender::new(Route::Undecided)),
    };
    held().send_modify(|ways| {
        ways.insert(base.clone(), way.clone());
    });
    let takes_over = has_address(&base) && !is_on_this_computer(&base);
    if takes_over {
        drop(rt::task::spawn(crate::net::takes_over(base, way)));
    }
}

pub fn release(base: &str, opener: &Arc<dyn Opener>) {
    held().send_if_modified(|ways| {
        let base = base.trim_end_matches('/');
        let held_by_this_opener = ways
            .get(base)
            .is_some_and(|way| Arc::ptr_eq(&way.opener, opener));
        held_by_this_opener && ways.remove(base).is_some()
    });
}

pub fn let_go(base: &str) {
    held().send_if_modified(|ways| ways.remove(base.trim_end_matches('/')).is_some());
}

pub(crate) fn of(base: &str) -> Option<Held> {
    held().borrow().get(base.trim_end_matches('/')).cloned()
}

/// What answers at the address of `base` may be another by now. A way is its node's by key, and its link says when
/// it falls.
pub(crate) fn doubts_address(base: &str) {
    if let Some(way) = of(base) {
        way.doubts(Route::Address);
    }
}

/// Resolves once `way` is no longer the one held for `base`.
pub(crate) async fn followed(base: &str, way: &Held) {
    let mut ways = held().subscribe();
    let is_followed =
        |ways: &HashMap<String, Held>| !ways.get(base).is_some_and(|held| held.same(way));
    let _ = ways.wait_for(is_followed).await;
}

/// The way that carries `base`, once one does, whether it is held already or not.
pub(crate) async fn carrying(base: &str) -> Held {
    let mut ways = held().subscribe();
    loop {
        let way = ways.borrow_and_update().get(base).cloned();
        let carries = async {
            match &way {
                Some(way) => way.taken(Route::Way).await,
                None => std::future::pending().await,
            }
        };
        let is_carried = tokio::select! {
            () = carries => true,
            _ = ways.changed() => false,
        };
        if let Some(way) = way.filter(|_| is_carried) {
            return way;
        }
    }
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
        .get(&way.at.node()?)
        .cloned()
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) mod tests;
