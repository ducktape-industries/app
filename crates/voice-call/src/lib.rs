//! One WebRTC voice call, Opus audio both ways and one text data channel, the offer made here and
//! the answer handed in: natively str0m on a thread of its own, the caller bringing the sound
//! (`native.rs`); in a browser the page's own peer connection, the caller bringing the microphone's
//! track and playing the peer's stream (`web.rs`).

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(target_family = "wasm"))]
pub use native::{Call, PACKET_SAMPLES, Played, start};
#[cfg(target_family = "wasm")]
pub use web::{Call, Played, Stream, start};

/// What a call tells its caller, in order: connected, each text the peer sent, losing its path and
/// finding it again, its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Media and the data channel are up.
    Connected,
    Reconnecting,
    /// One text message the peer sent on the data channel.
    Event(String),
    /// The call ended, in its words.
    Closed(String),
}

/// Why a call did not take an answer or a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The caller's input does not fit the call: a second answer, one that does not parse, or a
    /// message before the call connected.
    Malformed(String),
    /// The call or the network could not do it.
    Fault(String),
}
