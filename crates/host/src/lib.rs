//! The blind host core: what the desktop shell and the phone shell share.
//! It reaches a node, reads its roster, seats each program's view and draws
//! what the view sends; it knows no program by name and names no shell.
//!
//! - [`render`]: `ViewTree`, one wire tree drawn as GPUI elements.
//! - [`runtime`]: seats, views, the kernel relay, replies, notify, store,
//!   clipboard, the roster.
//! - [`runner`]: the wasmtime view runner (`contract::ViewRunner`), feature
//!   `wasmtime` (on by default; off on iOS, whose runner is
//!   `crates/host-jsc`).
//! - [`backend`]: the node client and the frames the seated key signs, a
//!   view's wasm out of its program's blob, prefs, recent nodes, the app's
//!   own directories.
//! - [`code`]: code colouring: the grammar index the app carries, each grammar's
//!   module the runner keeps, a text's spans by capture name.
//! - [`fonts`], [`theme`], [`a11y`]: faces and fallbacks, the product theme,
//!   role/name/keyboard helpers for native controls.
//! - [`haptics`]: what the hand feels: the person's switches, and the one place a haptic is
//!   played from.
//! - [`perf`]: the performance journal.
//! - [`person_keys`] (feature `person-keys`): the keys an Apple security chip signs with for its person alone.
//! - [`memory`]: the app's memory by owner, beside the OS's own figures
//!   (`GET /inspect/memory`).
//! - [`motion`]: how a phone moves: each transition's duration and curve,
//!   Reduce Motion's cross-fade, a motion under way.
//! - [`intro`] (feature `intro`, on by default; a browser's shell leaves it off): the first
//!   opening, laid by both shells over their first screen.
//! - [`platform`]: the platform a shell runs on, which each wraps before it opens a window, so a look
//!   chosen spreads over what the windows last showed.
//! - [`ax`] (feature `door`, which the desktop and the phone turn on): the windows' trees, which
//!   the AX door serves while Debug mode is on.
//! - [`contract`]: THE interface file: what a shell gives the host
//!   (`OsServices`, `Boot`), feeds it (`Inbound`), and what a view runner
//!   implements. Read it first.
//! - [`session`]: the entities every shell draws from (`Session`,
//!   `Account`, `Chain`, `Screen`, `Rail`, `Seats`, `Notifications`,
//!   `Prefs`, `Toast`, and `Known`, the networks this device knows).
//! - [`start`]: `start(Boot) -> (Host, Inbound)`, the stores and entities
//!   made, the inbound drain spawned.
//!
//! `ARCHITECTURE.md` at the repository root holds the boundary contracts
//! this crate keeps with views, shells, runners and nodes.
//!
//! Without the `ui` feature (default on) the crate is what a view runner's
//! crate builds against: [`runtime`] without its seats' entities or
//! the clipboard, [`backend`], [`contract`] and [`perf`]; nothing that
//! draws, and no gpui-kit in its graph.

// without `ui`, what only the window half calls (a seat's entity, the
// clipboard's mount, the shell's session wiring) is never called
#![cfg_attr(not(feature = "ui"), allow(dead_code))]

#[macro_use(phrase, say)]
extern crate ducktape_locale as _;

#[cfg(feature = "ui")]
pub mod a11y;
#[cfg(test)]
mod allocations;
#[cfg(feature = "door")]
pub mod ax;
pub mod backend;
pub mod browser;
pub mod code;
pub mod contract;
#[cfg(feature = "ui")]
pub mod copies;
#[cfg(feature = "ui")]
pub mod crash;
pub mod disk;
#[cfg(feature = "ui")]
pub mod files;
#[cfg(feature = "ui")]
pub mod fonts;
#[cfg(all(feature = "ui", any(test, feature = "test-support")))]
pub mod frames;
pub mod haptics;
pub mod history;
pub mod http1;
#[cfg(feature = "ui")]
#[cfg_attr(not(feature = "intro"), path = "intro/none.rs")]
pub mod intro;
#[cfg(feature = "ui")]
pub mod kept;
#[cfg(feature = "ui")]
pub mod letters;
pub mod locale;
pub mod memory;
pub mod motion;
pub mod perf;
#[cfg(feature = "person-keys")]
pub mod person_keys;
#[cfg(feature = "ui")]
pub mod platform;
#[cfg(feature = "ui")]
pub mod qr;
#[cfg(feature = "ui")]
pub mod render;
pub mod runner;
pub mod runtime;
pub mod secrets;
pub(crate) mod send_trace;
#[cfg(feature = "ui")]
pub mod session;
pub mod shortcuts;
#[cfg(feature = "ui")]
pub mod soft_keyboard;
pub mod spent;
#[cfg(feature = "ui")]
pub mod start;
pub mod teardown;
#[cfg(feature = "ui")]
pub mod text_input;
#[cfg(feature = "ui")]
pub mod theme;
#[cfg(all(feature = "ui", feature = "recovery"))]
pub mod word_places;

ducktape_locale::sentences!();
