//! Everything that crosses the process boundary and is every host's: the
//! node daemon's client is `noded_client` (`crates/noded-client`), shared
//! with the phone; here is the one signing key held in memory and the
//! frames it signs ([`session`]); the identity flows onto an account
//! ([`identity`]), joining it from another device ([`join`]), with a passkey ([`passkey`]) or with a
//! recovery key (`recovery`, feature `recovery`), and what of it signs only once its person was checked
//! ([`guard`]); the blobs read from the
//! node, kept on disk by their ids ([`blobs`]); a view's
//! wasm out of its program's blob ([`views`]); prefs.json ([`prefs`]),
//! one record per network this device knows ([`networks`]); the access info each node gave this device
//! (`access`), the networks it opens by their link (`by_link`), what a person brings to open either (`opening`) and the
//! reach from anywhere both feed (`reach`), all feature `reach`; the computers it knows each network by (`known_by`,
//! feature `known-by`); where the host keeps its files ([`dirs`], the shell's word). What only the desktop runs (this device's
//! key in the OS store, the key directory, a passkey's touch through the auth
//! page and its loopback listener, invite minting with the node this machine
//! runs) stays in the desktop shell's `backend/`.

#[cfg(feature = "reach")]
mod access;
pub mod app_log;
pub mod blobs;
#[cfg(feature = "reach")]
pub mod by_link;
mod choices;
mod door;
pub mod founding;
pub mod guard;
pub mod identity;
pub mod join;
#[cfg(feature = "known-by")]
pub mod known_by;
#[cfg(feature = "known-by")]
mod leads_in;
#[cfg_attr(not(feature = "live-client"), allow(dead_code))]
pub mod live;
mod networks;
pub mod notices_view;
#[cfg(feature = "reach")]
mod opening;
pub mod passkey;
mod prefs;
pub mod programs;
#[cfg(feature = "reach")]
pub mod reach;
#[cfg(feature = "recovery")]
pub mod recovery;
mod session;
mod spotlight_recent;
pub mod spotlight_view;
pub mod upgrade;
pub mod views;
mod words;

/// What recovery words made earlier do not do yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retype {
    OpenMessages,
    Move,
}

/// What recovery words are typed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// To add this device to the account they are of.
    ToJoin,
    Again(Retype),
    /// To let this device, on the account already, approve as its person.
    ToApprove,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoveryWords {
    pub open_messages: bool,
    pub retype: Option<Retype>,
}

/// What became of the recovery words this device showed and its account had yet to hold: each phrase whose key is on
/// it now or was turned down, why the last of those waits that the network did not answer for, and of those that this
/// device adds only once their person has pressed again and was checked.
#[derive(Default)]
pub struct ShownWords {
    pub settled: Vec<(zeroize::Zeroizing<String>, Result<(), Phrase>)>,
    pub waits: Option<Phrase>,
    pub for_a_press: Option<Phrase>,
}

/// Where the host keeps its files: the shell's word (`contract::Dirs`).
pub fn dirs() -> &'static crate::contract::Dirs {
    crate::contract::os().dirs()
}
#[cfg(feature = "reach")]
pub use access::{
    HeldAccess, device_invite, drop_another, held_access, held_in, note_access, note_proof,
    open_access, spend_invite,
};
#[cfg(feature = "reach")]
pub use by_link::{adds_a_device, bare_link, is_led_by_the_link};
#[cfg(feature = "known-by")]
pub use finding::Card;
#[cfg(feature = "known-by")]
pub(crate) use known_by::note_card;
#[cfg(feature = "known-by")]
pub use leads_in::{address_of_a_device, lead_to, link_of_a_device, note_ways_there};
#[cfg(feature = "reach")]
pub(crate) use networks::note_node;
#[cfg(feature = "reach")]
pub use opening::{
    Brought, brought, leads_to_a_network, opens_a_network, opens_as_written, written,
};
#[cfg(feature = "reach")]
pub use reach::why_unreached;

/// What this device heard of what leads any other to a network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WayThere {
    Unheard,
    Nothing,
    By(Lead),
}

impl WayThere {
    pub fn lead(&self) -> Option<&Lead> {
        match self {
            Self::By(lead) => Some(lead),
            Self::Unheard | Self::Nothing => None,
        }
    }
}

/// What leads any device to a network and lets nobody in, for a person to show, copy or read out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lead {
    pub by: LeadBy,
    pub to: String,
    /// Whether whoever gets there may make an account. None where the network did not say.
    pub anyone_joins: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeadBy {
    /// The network's own link, which an app opens wherever it is.
    Link,
    /// A node of it on the web, which a browser opens too.
    Address,
}

/// The link of a network with nothing else in it, and the URL its node opens at here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BareLink {
    pub link: String,
    pub node: String,
}

/// Whether this build finds a network by its link and reads access info, so an invite is of use to it.
pub const READS_ACCESS: bool = cfg!(feature = "reach");

#[cfg(not(feature = "reach"))]
pub fn opens_a_network(_: &str) -> bool {
    false
}

#[cfg(not(feature = "reach"))]
pub fn opens_as_written(_: &str) -> bool {
    false
}

#[cfg(not(feature = "reach"))]
pub fn bare_link(_: &ducklink::ChainId) -> Option<BareLink> {
    None
}

#[cfg(not(feature = "reach"))]
pub fn adds_a_device(_: &str) -> bool {
    false
}

#[cfg(not(feature = "reach"))]
pub fn is_led_by_the_link(_: &[NetworkRecord], _: &str) -> bool {
    false
}

#[cfg(not(feature = "known-by"))]
pub fn lead_to(_: &[NetworkRecord], _: &str) -> WayThere {
    WayThere::Unheard
}

#[cfg(not(feature = "known-by"))]
pub fn link_of_a_device(_: &str) -> Option<String> {
    None
}

#[cfg(not(feature = "known-by"))]
pub fn address_of_a_device(_: &[NetworkRecord], _: &str) -> Option<String> {
    None
}

#[cfg(not(feature = "known-by"))]
pub fn note_ways_there(_: &str, _: &noded_client::identity::WaysThere) -> bool {
    false
}

#[cfg(not(feature = "reach"))]
pub fn why_unreached(_: &str) -> crate::locale::Phrase {
    crate::locale::Phrase::default()
}

/// What a network's nodes say of it (`/v1/card`), which only an app that knows networks by their computers reads.
#[cfg(not(feature = "known-by"))]
#[derive(Clone, Debug)]
pub enum Card {}

/// A device holds no access info to hand out without `reach`.
#[cfg(not(feature = "reach"))]
pub async fn device_invite(_: &noded_client::Client) -> Option<(Vec<u8>, String)> {
    None
}
pub use choices::{
    Chosen, Shortcuts, SpotlightFrom, language_of, load_choices, look_of, put, save_choice,
    shortcuts_of, spotlight_of,
};
pub use door::{HeardDoor, note_door};
#[cfg(any(test, feature = "test-support"))]
pub use networks::records_of;
pub use networks::{
    Face, Holder, NetworkPlace, NetworkRecord, NodeRecord, RecentEndpoint, forget_endpoint,
    has_address, keyring_of, load_verification, move_network, named, networks, networks_in,
    note_account, note_endpoint, note_without_account, placed, recent_endpoints, recent_of,
    save_halo_on, save_verification,
};
pub(crate) use networks::{load_opened, moves as network_moves, save_notices, save_opened};
#[cfg(feature = "ui")]
pub(crate) use networks::{note_answered, note_block_time, note_face, note_picture, verified_in};
pub use noded_client::Client as RpcClient;
pub use noded_client::wire::{Layer, Status as NodeStatus};
#[cfg(test)]
pub use prefs::hold_pictures_in;
#[cfg(any(test, feature = "test-support"))]
pub use prefs::prefs_reads;
pub use prefs::{
    Appearance, Layout, device_view_bytes, edit_prefs, layouts, load_appearance, load_debug,
    load_intro_waits, load_launcher_shortcut, load_layout, load_login_asked, load_motion,
    load_open_groups, load_sidebar_width, load_text_size, load_view_bytes, memory_bounds,
    read_prefs, save_appearance, save_debug, save_group_open, save_intro_passed,
    save_launcher_shortcut, save_layout, save_login_asked, save_motion, save_sidebar_width,
    save_text_size, save_view_bytes, seat_views_in, view_bytes,
};
pub use prefs::{load_haptics, load_openh264, save_haptics, save_openh264};
pub use session::{
    Asks, KeySeat, KeySeats, NetworkSeat, Opened, RefusedReader, Seated, Unopened, signed_query,
    unsigned,
};
#[cfg(any(test, feature = "test-support"))]
pub use session::{test_seat, test_seats};
pub use spotlight_recent::{RecentRow, SpotlightRecent, load_spotlight_recent, note_spotlight};
#[cfg(feature = "ui")]
pub(crate) use words::NetworksWords;

use std::path::Path;

use ducktape_locale::Phrase;
use view_wire::methods::refusal;

pub use publisher::AUTH_PAGE;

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
/// own token; whatever else came, or did not, gets the app's: `rpc_client`
/// when nothing reached the node, `node_failed` when the request may have
/// and the answer is what went missing — a write's caller must not treat
/// the two alike. Views show the message as it is, so it is a sentence of
/// the app's in the reader's language, and what stood in the way is the
/// log's. Why the network is away is `session::Silence`'s to say.
pub fn refused(error: noded_client::Error) -> view_wire::Error {
    use crate::sentences::{this_network_didnt_answer_properly, this_networks_answer_did_not};
    use noded_client::Error;
    let why = error.to_string();
    match error {
        Error::Refused(refusal) => view_wire::Error::new(refusal.reason, refusal.sentence),
        Error::Unreachable(_) | Error::Offline(_) => unreached(why),
        Error::Transport(_) => unanswered(refusal::NODE_FAILED, this_networks_answer_did_not, why),
        Error::Failed { .. } | Error::NotANode { .. } => unanswered(
            refusal::NODE_FAILED,
            this_network_didnt_answer_properly,
            why,
        ),
        Error::Decode(_) => unanswered(
            view_wire::code::UNEXPECTED_REPLY,
            this_network_didnt_answer_properly,
            why,
        ),
        Error::Another(said) => unanswered(refusal::RPC_CLIENT, said, why),
        Error::StandIn(why) => session::unsigned(why),
    }
}

pub(crate) fn not_shown_here(why: impl std::fmt::Display) -> view_wire::Error {
    let said = crate::sentences::this_network_does_not_show;
    unanswered(view_wire::code::UNAUTHORIZED, said, why)
}

pub(crate) fn unreached(why: impl std::fmt::Display) -> view_wire::Error {
    let said = crate::sentences::this_network_cant_be_reached;
    unanswered(refusal::RPC_CLIENT, said, why)
}

fn unanswered(code: &str, said: Phrase, why: impl std::fmt::Display) -> view_wire::Error {
    tracing::debug!(target: "ducktape::app", %why, "{}", said.english());
    let said = said.said(crate::contract::os().tongue());
    view_wire::Error::new(code, said.to_string())
}

/// A sentence for a connection attempt that never reached a node at
/// `host`, in this device's noun, or what the node there said.
pub fn connect_error(host: &Phrase, error: &noded_client::Error) -> Phrase {
    let device = crate::contract::os().facts().device_noun;
    noded_client::words::unreachable(host, error, &device).unwrap_or_else(|| error.said())
}

/// Reads a device file through `parse`. A missing file is `Ok(None)`. A file
/// that will not parse is not trusted and not deleted: it is on its way to
/// `<name>.bad` (one kept, a newer one replaces it), warned about once with
/// its path and the error, and answers `Ok(None)` like a missing one. Any
/// other read error (permission, IO) stays an `Err`.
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
    drop(crate::disk::set_aside(path, parse));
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
    use super::{refusal, refused};
    use noded_client::Error;
    use view_wire::code;

    #[test]
    fn a_view_hears_in_the_apps_own_words_that_its_network_did_not_answer() {
        let its_own = || noded_client::words::own("<html> at http://127.0.0.1:18141/v1/status");
        let failed = |status: u16, sentence: &str| Error::Failed {
            status,
            sentence: sentence.into(),
        };
        let unread = abi::Refusal::new(abi::reason::ANCHOR, "Unexpected length of input");
        let nothing = "This network can't be reached right now.";
        let lost = "This network's answer did not come back.";
        let amiss = "This network didn't answer properly.";
        for (error, code, says) in [
            (Error::Unreachable(its_own()), refusal::RPC_CLIENT, nothing),
            (Error::Offline(its_own()), refusal::RPC_CLIENT, nothing),
            (Error::Transport(its_own()), refusal::NODE_FAILED, lost),
            (Error::NotANode { status: 502 }, refusal::NODE_FAILED, amiss),
            (failed(502, ""), refusal::NODE_FAILED, amiss),
            (failed(403, "forbidden"), refusal::NODE_FAILED, amiss),
            (Error::Decode(unread), code::UNEXPECTED_REPLY, amiss),
        ] {
            let said = refused(error);
            assert_eq!((said.code.as_str(), said.message.as_str()), (code, says));
        }
    }

    #[test]
    fn what_is_not_the_network_known_here_is_said_as_it_came() {
        let words = noded_client::words::no_node();
        let said = refused(Error::Another(words.clone()));
        assert_eq!(said.code, refusal::RPC_CLIENT);
        assert_eq!(said.message, words.english().to_string());
    }
}
