//! The device registry's wire: what a device tells the push server
//! (`crates/pushd`) so the server carries an account's notices to it. One
//! shape, kept here so the phone that signs it and the server that checks
//! it compile the same bytes.
//!
//! A [`Registration`] names the chain, the account, the key the device
//! holds on that account, which kind of token it is (`voip`, `apns`,
//! `fcm`, `web`) and the token itself (empty: the device is leaving). It is signed
//! by that key over [`NAMESPACE`] and [`Registration::preimage`], the way a
//! frame to the node is (`noded_client::Signer::sign`, commonware's
//! `union_unique` framing). The server accepts it when the signature
//! verifies, `at` is within its window and newer than the last it kept for
//! the key and kind (a replayed one changes nothing), and the chain's
//! identity program says the key acts as the account. One with a token may
//! carry the device's reader key for the account (`reader`, the hex seed of
//! a key identity says reads as the account and signs nothing): the
//! server's notifiers read as the account with it. It is outside the
//! preimage: a reader that does not read as the account reads no more than
//! none.
//!
//! A desk (the desktop app, open) holds one connection to the server per
//! network ([`ATTEND_ROUTE`], a WebSocket), opened by an [`Attend`] its key
//! signs over [`ATTEND_NAMESPACE`]: the server routes each notice to one
//! place, a focused desk's connection or else the phones ([`Down`], [`Up`]).
//! The server takes an attend only for an account whose notices it reads,
//! by the reader key a phone of it registered; a desk it does not take
//! raises its own banners.
//! A device that read what a notice was about says so ([`Up::Seen`] on a
//! desk's connection, a [`Seen`] to [`SEEN_ROUTE`] from a phone), and the
//! server takes the notice down on every device it went to.
//!
//! The server's address is the device's own setting (`push_server` in the
//! prefs), the production server when none is set.

use crate::runtime::notify::{Notice, NoticeKind};
use serde::{Deserialize, Serialize};

/// What the key signs over: a registration, never a frame to a node.
pub const NAMESPACE: &[u8] = b"ducktape-push";

/// Where a registration goes, under the server's origin.
pub const ROUTE: &str = "/v1/devices";

/// What a desk's key signs its [`Attend`] over.
pub const ATTEND_NAMESPACE: &[u8] = b"ducktape-push-attend";

/// What a device's key signs a [`Seen`] over.
pub const SEEN_NAMESPACE: &[u8] = b"ducktape-push-seen";

/// Where a desk opens its connection (a WebSocket), under the server's origin.
pub const ATTEND_ROUTE: &str = "/v1/attend";

/// Where a device posts a [`Seen`], under the server's origin.
pub const SEEN_ROUTE: &str = "/v1/seen";

/// The push server a device registers with when its prefs name none.
pub const DEFAULT_SERVER: &str = "https://push.ducktape.industries";

/// How far from the server's clock a registration's `at` may be, in
/// milliseconds: a phone's clock is seldom a minute off, and a message
/// older than this is refused outright, whatever the server kept.
pub const AT_WINDOW_MS: u64 = 5 * 60 * 1000;

/// The scheme of the key that signs a registration, an attend or a seen; a
/// message that names none was signed by an Ed25519 key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyScheme {
    /// A device's classical key.
    #[default]
    Ed25519,
    /// The ML-DSA-65 key a device moves to.
    MlDsa65,
}

impl KeyScheme {
    pub fn of(scheme: abi::Scheme) -> Option<Self> {
        match scheme {
            abi::Scheme::Ed25519 => Some(KeyScheme::Ed25519),
            abi::Scheme::MlDsa65 => Some(KeyScheme::MlDsa65),
            _ => None,
        }
    }

    fn is_ed25519(&self) -> bool {
        *self == KeyScheme::Ed25519
    }
}

/// One device's token on one account of one chain, signed by the device's
/// key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    /// The chain id as the session names it, `<network>#<salt>`
    /// (`ducklink::ChainId`'s text; a `duck://` link spells the same with `-`).
    pub chain: String,
    pub account: u64,
    pub key: String,
    #[serde(default, skip_serializing_if = "KeyScheme::is_ed25519")]
    pub scheme: KeyScheme,
    /// `voip` (an iPhone's PushKit token, for a call), `apns` (its
    /// remote-notification token, for a notice and a withdraw), `fcm` (an
    /// Android phone's Firebase token, for everything), `web` (a browser's
    /// push subscription, for everything).
    pub kind: String,
    /// The OS's token, hex for APNs, a subscription's JSON for `web`; empty
    /// when the device is leaving.
    pub token: String,
    /// `production` or `sandbox`: which of Apple's servers takes an APNs
    /// token (a build signed for development gets sandbox tokens); empty
    /// for `fcm` and `web`.
    pub env: String,
    /// When it was signed, unix milliseconds.
    pub at: u64,
    /// The key's signature over [`Self::preimage`], hex.
    pub sig: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reader: String,
}

impl Registration {
    /// The bytes the key signs: each field but the signature, one per
    /// line, in this order.
    pub fn preimage(&self) -> Vec<u8> {
        format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}",
            self.chain, self.account, self.key, self.kind, self.token, self.env, self.at
        )
        .into_bytes()
    }
}

/// A desk's first message on its connection: the chain, the account and
/// the key it holds there, signed by that key over [`ATTEND_NAMESPACE`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attend {
    /// The chain id, as [`Registration::chain`].
    pub chain: String,
    pub account: u64,
    pub key: String,
    #[serde(default, skip_serializing_if = "KeyScheme::is_ed25519")]
    pub scheme: KeyScheme,
    /// When it was signed, unix milliseconds.
    pub at: u64,
    /// The key's signature over [`Self::preimage`], hex.
    pub sig: String,
}

impl Attend {
    /// The bytes the key signs: each field but the signature, one per line.
    pub fn preimage(&self) -> Vec<u8> {
        format!(
            "{}\n{}\n{}\n{}",
            self.chain, self.account, self.key, self.at
        )
        .into_bytes()
    }
}

/// A device read what was posted under `tag`, signed by its key over
/// [`SEEN_NAMESPACE`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The chain id, as [`Registration::chain`].
    pub chain: String,
    pub account: u64,
    pub key: String,
    #[serde(default, skip_serializing_if = "KeyScheme::is_ed25519")]
    pub scheme: KeyScheme,
    /// The notice's tag, `<program>/<tag>`.
    pub tag: String,
    /// When it was signed, unix milliseconds.
    pub at: u64,
    /// The key's signature over [`Self::preimage`], hex.
    pub sig: String,
}

impl Seen {
    /// The bytes the key signs: each field but the signature, one per line.
    pub fn preimage(&self) -> Vec<u8> {
        format!(
            "{}\n{}\n{}\n{}\n{}",
            self.chain, self.account, self.key, self.tag, self.at
        )
        .into_bytes()
    }
}

/// What the server sends down a desk's connection, one JSON text message each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Down {
    /// The attend was taken: the server carries this chain's notices for the desk.
    Attending,
    /// A notice routed to this desk.
    Notice(Carried),
    /// Take down what stands under `tag`.
    Withdraw { tag: String },
}

/// What a desk sends up its connection, one JSON text message each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Up {
    /// Whether one of the desk's windows is in front now.
    Focused(bool),
    /// The person read what was posted under `tag`.
    Seen {
        tag: String,
    },
    Paused {
        until: u64,
    },
}

/// A notice as the server carries it to a desk: [`Notice`]'s words, with
/// its chain the connection's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carried {
    pub title: String,
    pub body: String,
    /// `<program>/<tag>`, or empty.
    pub tag: String,
    pub program: String,
    pub link: String,
    /// A call, not a notice.
    pub call: bool,
    pub until: u64,
    pub end_link: String,
    #[serde(default)]
    pub attention: bool,
    #[serde(default)]
    pub answers: Vec<crate::runtime::notify::NoticeAnswer>,
    #[serde(default)]
    pub opens_on_device: bool,
}

impl Carried {
    /// `notice` as it goes down a connection.
    pub fn of(notice: &Notice) -> Self {
        Self {
            title: notice.title.clone(),
            body: notice.body.clone(),
            tag: notice.tag.clone(),
            program: notice.program.clone(),
            link: notice.link.clone(),
            call: notice.kind == NoticeKind::Call,
            until: notice.until,
            end_link: notice.end_link.clone(),
            attention: notice.attention,
            answers: notice.answers.clone(),
            opens_on_device: notice.opens_on_device,
        }
    }

    /// The notice it carries, of `chain`.
    pub fn notice(&self, chain: &str) -> Notice {
        Notice {
            title: self.title.clone(),
            body: self.body.clone(),
            tag: self.tag.clone(),
            program: self.program.clone(),
            link: self.link.clone(),
            kind: match self.call {
                true => NoticeKind::Call,
                false => NoticeKind::Notice,
            },
            until: self.until,
            end_link: self.end_link.clone(),
            chain: chain.to_owned(),
            attention: self.attention,
            answers: self.answers.clone(),
            opens_on_device: self.opens_on_device,
        }
    }
}

/// The push server this device registers with: the prefs' `push_server`,
/// else [`DEFAULT_SERVER`]; never with a trailing slash.
pub fn server() -> String {
    crate::backend::read_prefs()
        .ok()
        .and_then(|prefs| prefs["push_server"].as_str().map(str::to_owned))
        .filter(|server| !server.is_empty())
        .unwrap_or_else(|| DEFAULT_SERVER.to_owned())
        .trim_end_matches('/')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preimage_names_every_field_but_the_signature_the_scheme_and_the_reader() {
        let registration = Registration {
            chain: "testkit-0a1b2c3d".into(),
            account: 15,
            key: "ab".into(),
            scheme: KeyScheme::Ed25519,
            kind: "voip".into(),
            token: "cd".into(),
            env: "sandbox".into(),
            at: 1_700_000_000_000,
            sig: "ff".into(),
            reader: "ee".repeat(32),
        };
        assert_eq!(
            registration.preimage(),
            b"testkit-0a1b2c3d\n15\nab\nvoip\ncd\nsandbox\n1700000000000"
        );
        let other = Registration {
            token: "ce".into(),
            ..registration.clone()
        };
        assert_ne!(other.preimage(), registration.preimage());
        let signed_again = Registration {
            sig: "00".into(),
            ..registration.clone()
        };
        assert_eq!(signed_again.preimage(), registration.preimage());
        let no_reader = Registration {
            reader: String::new(),
            ..registration.clone()
        };
        assert_eq!(no_reader.preimage(), registration.preimage());
        let moved = Registration {
            scheme: KeyScheme::MlDsa65,
            ..registration.clone()
        };
        assert_eq!(moved.preimage(), registration.preimage());
    }

    #[test]
    fn a_message_that_names_no_scheme_was_signed_by_an_ed25519_key() {
        let unnamed = r#"{"chain":"c","account":1,"key":"ab","at":2,"sig":"ff"}"#;
        let attend: Attend = serde_json::from_str(unnamed).unwrap();
        assert_eq!(attend.scheme, KeyScheme::Ed25519);
        assert_eq!(serde_json::to_string(&attend).unwrap(), unnamed);
        let moved = Attend {
            scheme: KeyScheme::MlDsa65,
            ..attend
        };
        let named = serde_json::to_string(&moved).unwrap();
        assert!(named.contains(r#""scheme":"ml_dsa65""#), "{named}");
        assert_eq!(serde_json::from_str::<Attend>(&named).unwrap(), moved);
    }

    #[test]
    fn an_attend_and_a_seen_sign_every_field_but_the_signature() {
        let attend = Attend {
            chain: "testkit-0a1b2c3d".into(),
            account: 15,
            key: "ab".into(),
            scheme: KeyScheme::Ed25519,
            at: 1_700_000_000_000,
            sig: "ff".into(),
        };
        assert_eq!(
            attend.preimage(),
            b"testkit-0a1b2c3d\n15\nab\n1700000000000"
        );
        let seen = Seen {
            chain: "testkit-0a1b2c3d".into(),
            account: 15,
            key: "ab".into(),
            scheme: KeyScheme::Ed25519,
            tag: "chat/#room".into(),
            at: 1_700_000_000_000,
            sig: "ff".into(),
        };
        assert_eq!(
            seen.preimage(),
            b"testkit-0a1b2c3d\n15\nab\nchat/#room\n1700000000000"
        );
    }

    #[test]
    fn a_carried_notice_comes_back_as_it_went() {
        let notice = Notice {
            title: "ada".into(),
            body: "hi".into(),
            tag: "chat/#room".into(),
            program: "chat".into(),
            link: "duck://chat/room".into(),
            kind: NoticeKind::Call,
            until: 9,
            end_link: "duck://chat/end".into(),
            chain: "testkit#0a1b2c3d".into(),
            attention: false,
            answers: Vec::new(),
            opens_on_device: true,
        };
        let line = serde_json::to_string(&Down::Notice(Carried::of(&notice))).unwrap();
        let Down::Notice(back) = serde_json::from_str(&line).unwrap() else {
            panic!("not a notice: {line}");
        };
        assert_eq!(back.notice("testkit#0a1b2c3d"), notice);
        assert_eq!(
            serde_json::to_string(&Up::Seen { tag: "t".into() }).unwrap(),
            r#"{"seen":{"tag":"t"}}"#
        );
    }
}
