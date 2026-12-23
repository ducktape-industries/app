//! Everything that crosses the process boundary and is every host's: the
//! node daemon's client is `noded_client` (`crates/noded-client`), shared
//! with the phone; here is the one signing key held in memory and the
//! frames it signs ([`session`]); the identity flows onto an account
//! ([`identity`]), joining it from another device ([`join`]), with a passkey ([`passkey`]) or with a
//! recovery key (`recovery`, feature `recovery`); the blobs read from the
//! node, kept on disk by their ids ([`blobs`]); asking an agent from
//! Spotlight, among those harness says the account may ask ([`quickchat`]); finding typed text in message and page
//! bodies for Spotlight ([`search`]); a view's
//! wasm out of its program's blob ([`views`]); prefs.json ([`prefs`]),
//! one record per network this device knows ([`networks`]); the access info each node gave this device
//! (`access`) and the reach from anywhere it feeds (`reach`), both feature `reach`; where the host keeps its files
//! ([`dirs`], the shell's word). What only the desktop runs (this device's
//! key in the OS store, the key directory, a passkey's touch through the auth
//! page and its loopback listener, invite minting with the node this machine
//! runs) stays in the desktop shell's `backend/`.

#[cfg(feature = "reach")]
mod access;
pub mod app_log;
pub mod blobs;
pub mod founding;
pub mod identity;
pub mod join;
#[cfg_attr(not(feature = "live-client"), allow(dead_code))]
pub mod live;
mod networks;
pub mod passkey;
mod prefs;
pub mod quickchat;
#[cfg(feature = "reach")]
pub mod reach;
#[cfg(feature = "recovery")]
pub mod recovery;
pub mod search;
mod session;
mod spotlight_recent;
pub mod upgrade;
pub mod views;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retype {
    OpenMessages,
    Move,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoveryWords {
    pub open_messages: bool,
    pub retype: Option<Retype>,
}

/// Where the host keeps its files: the shell's word (`contract::Dirs`).
pub fn dirs() -> &'static crate::contract::Dirs {
    crate::contract::os().dirs()
}
#[cfg(feature = "reach")]
pub use access::{
    HeldAccess, access_pasted, device_invite, drop_another, held_access, held_in, note_access,
    note_proof, open_access, spend_invite,
};

/// A device holds no access info to hand out without `reach`.
#[cfg(not(feature = "reach"))]
pub fn device_invite(_: &str) -> Option<(Vec<u8>, String)> {
    None
}
#[cfg(any(test, feature = "test-support"))]
pub use networks::records_of;
pub use networks::{
    Holder, NetworkPlace, NetworkRecord, NodeRecord, RecentEndpoint, add_networks, forget_endpoint,
    has_address, keyring_of, load_verification, move_network, named, networks, networks_in,
    note_account, note_endpoint, placed, recent_endpoints, recent_of, save_halo_on,
    save_verification, without_networks,
};
pub(crate) use networks::{load_opened, moves as network_moves, save_notices, save_opened};
#[cfg(feature = "ui")]
pub(crate) use networks::{note_picture, verified_in};
pub use noded_client::Client as RpcClient;
pub use noded_client::wire::{Layer, Status as NodeStatus};
#[cfg(any(test, feature = "test-support"))]
pub use prefs::prefs_reads;
pub use prefs::{
    Appearance, Layout, device_view_bytes, edit_prefs, load_appearance, load_debug,
    load_launcher_shortcut, load_layout, load_login_asked, load_look, load_motion,
    load_open_groups, load_sidebar_width, load_text_size, load_view_bytes, memory_bounds,
    read_prefs, save_appearance, save_debug, save_group_open, save_launcher_shortcut, save_layout,
    save_login_asked, save_look, save_motion, save_sidebar_width, save_text_size, save_view_bytes,
    seat_views_in, view_bytes,
};
pub use prefs::{
    load_haptics, load_language, load_openh264, save_haptics, save_language, save_openh264,
};
pub use session::{KeySeat, KeySeats, NetworkSeat, Opened, Seated, signed_query, unsigned};
#[cfg(any(test, feature = "test-support"))]
pub use session::{test_seat, test_seats};
pub use spotlight_recent::{RecentRow, SpotlightRecent, load_spotlight_recent, note_spotlight};

use std::path::Path;

use ducktape_locale::{Phrase, Tongue, phrase};
use view_wire::methods::refusal;

/// The live auth page. Its host IS the RP ID every passkey is scoped to,
/// and its relay carries a device join.
pub const AUTH_PAGE: &str = "https://auth.ducktape.industries/";

/// The auth page this build talks to: `DUCKTAPE_AUTH_PAGE`, else the live one.
pub fn auth_page() -> String {
    std::env::var("DUCKTAPE_AUTH_PAGE").unwrap_or_else(|_| AUTH_PAGE.to_owned())
}

/// A client for the node at `base`, timed as `io.rpc_client`.
pub fn rpc_client(base: impl Into<String>) -> RpcClient {
    let _timed = crate::perf::time(crate::perf::Key::Shell, "io.rpc_client");
    reading(RpcClient::new(base))
}

/// Whatever node answers at `address` itself, whichever node this device follows there.
pub fn address_client(address: impl Into<String>) -> RpcClient {
    reading(RpcClient::at(address))
}

fn reading(client: RpcClient) -> RpcClient {
    let reader = |_: &str| crate::contract::os().reader();
    client.reading_as(std::sync::Arc::new(reader))
}

/// The roles a test node's status names.
#[cfg(any(test, feature = "test-support"))]
pub fn test_roles() -> abi::Roles {
    abi::Roles::from_iter([
        (abi::role::PROGRAMS, "programs"),
        (abi::role::VALIDATORS, "valset"),
        (abi::role::IDENTITY, "identity"),
        (abi::role::BLOBS, "blobs"),
        (abi::role::AWAITS, "awaits"),
    ])
}

/// A refusal the NODE or the PROGRAM authored, carried through with its
/// own token; a transport failure gets the app's: `rpc_client` when nothing
/// reached the node, `node_failed` when the request may have and the answer
/// is what went missing — a write's caller must not treat the two alike.
pub fn refused(error: noded_client::Error) -> view_wire::Error {
    use noded_client::Error;
    match error {
        Error::Refused(refusal) => view_wire::Error::new(refusal.reason, refusal.sentence),
        Error::Decode(refusal) => {
            view_wire::Error::new(view_wire::code::UNEXPECTED_REPLY, refusal.sentence)
        }
        Error::Failed { status, sentence } => {
            view_wire::Error::new(refusal::NODE_FAILED, format!("{status}: {sentence}"))
        }
        Error::NotANode { status } => view_wire::Error::new(
            refusal::NODE_FAILED,
            format!("{status}: {}", noded_client::NOT_A_NODE),
        ),
        Error::Unreachable(why) | Error::Offline(why) => {
            view_wire::Error::new(refusal::RPC_CLIENT, why.of(Tongue::English).to_string())
        }
        Error::Transport(why) => view_wire::Error::new(
            refusal::NODE_FAILED,
            format!("no answer came back: {}", why.of(Tongue::English)),
        ),
    }
}

/// A sentence for the person, off what reading this device's key answered.
pub fn user_error(message: String) -> Phrase {
    let password_refused = message.contains("corrupt or wrong password");
    if password_refused {
        return phrase("Wrong password.", "암호가 틀렸습니다.");
    }
    if message.contains("`ducktape ") {
        return phrase(
            "This device's key needs attention: try again, or read without a key.",
            "이 기기의 키를 확인해야 합니다. 다시 시도하거나 키 없이 읽으세요.",
        );
    }
    phrase(
        format!("This device's key could not be read: {message}"),
        format!("이 기기의 키를 읽지 못했습니다: {message}"),
    )
}

/// A sentence for a connection attempt that never reached a node at
/// `host`: the common shapes are `noded_client::words::unreachable`'s, in
/// this device's noun; any other is `noded_client::identity::node_error`'s.
pub fn connect_error(host: &Phrase, error: &noded_client::Error) -> Phrase {
    let device = crate::contract::os().facts().device_noun.into();
    noded_client::words::unreachable(host, &error.to_string(), &device)
        .unwrap_or_else(|| noded_client::identity::node_error(error))
}

/// Reads a device file through `parse`. A missing file is `Ok(None)`. A file
/// that will not parse is not trusted and not deleted: it is renamed to
/// `<name>.bad` (one kept, a newer one replaces it), warned about once with
/// its path and the error, and answers `Ok(None)` like a missing one, or what
/// another instance kept in its place meanwhile. Any other read error
/// (permission, IO) stays an `Err`.
pub fn read_or_set_aside<T, E: std::fmt::Display>(
    path: &Path,
    parse: impl Fn(&[u8]) -> Result<T, E> + Copy + Send + Sync + 'static,
) -> std::io::Result<Option<T>> {
    let disk = crate::contract::os().disk();
    let Some(bytes) = disk.read(path)? else {
        return Ok(None);
    };
    if let Ok(parsed) = parse(&bytes) {
        return Ok(Some(parsed));
    }
    if let Some(Err(refused)) = crate::disk::set_aside(path, parse).ended() {
        return Err(refused);
    }
    let now = disk.read(path)?;
    Ok(now.and_then(|bytes| parse(&bytes).ok()))
}

/// Takes `path` away from this process's reads, for a test of a file the
/// device cannot read. False, saying so, where the user reads a file whatever
/// its mode (root, as in a container): the case cannot be staged there.
#[cfg(any(test, feature = "test-support"))]
pub fn unreadable_for_test(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let refused = std::fs::File::open(path).is_err();
    if !refused {
        eprintln!(
            "skipping: this user reads {} whatever its mode (root?)",
            path.display()
        );
    }
    refused
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_error_never_lets_a_cli_command_through() {
        assert_eq!(
            *user_error("no wallet — run `ducktape wallet new <name>` first".into())
                .of(Tongue::English),
            "This device's key needs attention: try again, or read without a key."
        );
        assert_eq!(
            *user_error("corrupt or wrong password".into()).of(Tongue::Korean),
            "암호가 틀렸습니다."
        );
    }
}
