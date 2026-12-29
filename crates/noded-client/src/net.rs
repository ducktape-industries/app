//! The node's transport, one half per target, each serving `Client` the same calls: in a process
//! reqwest and tokio-tungstenite, in a browser the page's fetch and WebSocket.

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(not(target_family = "wasm"))]
pub(crate) use native::{Answer, Lost, Net, SOCKET_TAKES_HEADERS, takes_over};
#[cfg(not(target_family = "wasm"))]
pub use native::{Settled, Socket, is_offline};

#[cfg(target_family = "wasm")]
mod web;
#[cfg(target_family = "wasm")]
pub(crate) use web::{Answer, Lost, Net, SOCKET_TAKES_HEADERS};

#[cfg(not(target_family = "wasm"))]
pub(crate) fn of(deadlines: Option<(std::time::Duration, std::time::Duration)>, base: &str) -> Net {
    Net::new(deadlines).by(base)
}

#[cfg(target_family = "wasm")]
pub(crate) fn of(deadlines: Option<(std::time::Duration, std::time::Duration)>, _: &str) -> Net {
    Net::new(deadlines)
}

pub(crate) type Duplex = (
    futures::channel::mpsc::UnboundedSender<Vec<u8>>,
    rt::BoxStream<'static, crate::Result<Vec<u8>>>,
);

/// An item each time a socket is to be opened again, since another way leads to its node now.
pub(crate) type Leaves = rt::BoxStream<'static, ()>;
