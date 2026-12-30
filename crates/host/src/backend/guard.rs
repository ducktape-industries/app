//! The keys of an account that sign only once its person was checked (identity's guards), as this device uses them. It
//! has one of its own, which its security chip gives up to a face or a finger (`contract::PersonKeys`), kept as a
//! secret by the network and the account it was made for; or it reaches a passkey of the account (`passkey`). What
//! counts is signed by one of them, right after the person's yes (`runtime::kernel`'s `asking`).
use std::sync::{Arc, OnceLock};

use identity::{CONSENT_NAMESPACE, Consent, Key, Op};
use noded_client::Signer;
use noded_client::identity::settled;
use tokio::sync::watch;
use view_wire::Error;
use view_wire::code::{INVALID_INPUT, UNEXPECTED_REPLY, UNSUPPORTED};
use view_wire::methods::{GuardHere, PersonCheck, refusal};

use super::{NetworkSeat, RpcClient, passkey};
use crate::contract::{PersonKey, Unchecked, os};
use crate::locale::Phrase;

/// What signs an op that counts for an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    /// The key seated here, as for any op: the account has no guard.
    TheSeat,
    /// This device, once its person has passed its check.
    Here(Guard),
    /// Keys this device does not have, by what the account calls them.
    Elsewhere(Vec<String>),
}

/// A guard this device signs with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    pub check: PersonCheck,
    held: Held,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    OfThisDevice(Kept),
    /// The account's passkeys, any of which the browser may have.
    Passkeys(Vec<Vec<u8>>),
}

/// This device's own guard for an account, and the secret it is kept under.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    name: String,
    key: PersonKey,
}

impl Kept {
    /// Nothing the chip has no key for is offered as a guard again: Settings then makes a new one.
    async fn forget(&self) {
        let this = abi::encode(&self.key);
        let but_this = |kept: Option<Vec<u8>>| kept.filter(|kept| *kept != this);
        // one that stays kept is found gone again at the next signature
        let _ = crate::secrets::change(&self.name, but_this).await;
        made().send_replace(());
    }
}

/// Why nothing signed for the person.
#[derive(Debug)]
pub enum Unsigned {
    /// They turned the check down.
    No(Phrase),
    /// They said neither yes nor no, or a browser didn't tell which.
    NotNow(Phrase),
}

impl Unsigned {
    pub fn said(self) -> Phrase {
        let (Self::No(said) | Self::NotNow(said)) = self;
        said
    }
}

impl From<Unchecked> for Unsigned {
    fn from(why: Unchecked) -> Self {
        match why {
            Unchecked::Refused => Self::No(unchecked(why)),
            _ => Self::NotNow(unchecked(why)),
        }
    }
}

/// An account of a network, for which this device keeps a guard of its own.
#[derive(Clone, Copy, Debug)]
pub struct Whose<'a> {
    pub chain: &'a str,
    pub account: u64,
}

impl Whose<'_> {
    fn name(&self) -> String {
        let chain = crate::runtime::escaped(self.chain);
        format!("host-secret:guard:{chain}:{}", self.account)
    }

    /// The key made here for it. One that is kept and does not read is a refusal, never none, which would have a new
    /// key take its place.
    async fn kept(&self) -> Result<Option<Kept>, Phrase> {
        let name = self.name();
        let kept = crate::secrets::read(&name).await;
        let kept = kept.map_err(|refusal| {
            let why = refusal.sentence();
            phrase!(this_device_could_not_check_you, why)
        })?;
        let Some(kept) = kept else {
            return Ok(None);
        };
        let key = abi::decode(&kept).map_err(|error| {
            let why = error.to_string();
            phrase!(this_device_could_not_check_you, why)
        })?;
        Ok(Some(Kept { name, key }))
    }

    /// A guard this device made for it, as the account would hold it.
    #[cfg(test)]
    pub async fn made_for_test(&self, label: &str) -> Key {
        let made = os().person_keys().expect("a chip").make().await;
        let key = made.expect("the chip makes a key");
        let Kept { key, .. } = self.keep(key).await.expect("the device keeps it");
        Key {
            scheme: key.scheme,
            key: key.public,
            label: Some(label.into()),
            added_at: 1,
        }
    }

    async fn keep(&self, key: PersonKey) -> Result<Kept, Error> {
        let name = self.name();
        let kept = crate::secrets::keep(&name, Some(abi::encode(&key))).await;
        kept.map_err(|refusal| said(refusal::NO_CHECK, &refusal.sentence()))?;
        made().send_replace(());
        Ok(Kept { name, key })
    }
}

/// How this device's security chip checks its person now.
pub async fn check() -> Option<PersonCheck> {
    match os().person_keys() {
        Some(keys) => keys.check().await,
        None => None,
    }
}

fn made() -> &'static watch::Sender<()> {
    static MADE: OnceLock<watch::Sender<()>> = OnceLock::new();
    MADE.get_or_init(watch::Sender::default)
}

/// The person is back at the app, maybe from the system's settings, where a face or a finger is enrolled or taken off:
/// the app is told of neither.
pub fn look_again() {
    made().send_replace(());
}

/// Moves each time a guard is made here or found gone, and each time its person is back at the app.
pub fn follow() -> watch::Receiver<()> {
    made().subscribe()
}

/// `host.guard`: how this device checks its person, and its own guard for the account in front.
pub async fn here(whose: Option<Whose<'_>>) -> GuardHere {
    let check = check().await;
    let key = match whose {
        Some(whose) if check.is_some() => whose.kept().await.ok().flatten(),
        _ => None,
    };
    let passkey = passkey::signs_here().then_some(PersonCheck::Passkey);
    GuardHere {
        check: check.or(passkey),
        key: key.map(|kept| kept.key.public),
    }
}

impl By {
    /// `guards` are the account's, as identity answers them.
    pub async fn of(guards: Vec<Key>, whose: Whose<'_>) -> Result<Self, Phrase> {
        if guards.is_empty() {
            return Ok(Self::TheSeat);
        }
        let is_a_guard = |kept: &Kept| guards.iter().any(|guard| guard.key == kept.key.public);
        let own = match check().await {
            Some(check) => {
                let kept = whose.kept().await?.filter(is_a_guard);
                kept.map(|kept| (check, kept))
            }
            None => None,
        };
        if let Some((check, kept)) = own {
            return Ok(Self::Here(Guard {
                check,
                held: Held::OfThisDevice(kept),
            }));
        }
        let passkeys: Vec<Vec<u8>> = (guards.iter())
            .filter(|guard| identity::is_a_passkey(guard.scheme, guard.label.as_deref()))
            .map(|guard| guard.key.clone())
            .collect();
        if passkey::signs_here() && !passkeys.is_empty() {
            return Ok(Self::Here(Guard {
                check: PersonCheck::Passkey,
                held: Held::Passkeys(passkeys),
            }));
        }
        Ok(Self::Elsewhere(guards.iter().map(called).collect()))
    }
}

fn called(guard: &Key) -> String {
    let label = guard.label.as_ref().map(|label| label.trim());
    match label.filter(|label| !label.is_empty()) {
        Some(label) => label.to_owned(),
        None => design::short_hex(&abi::hex(&guard.key)),
    }
}

impl Guard {
    #[cfg(test)]
    pub fn for_test(check: PersonCheck, public: &[u8]) -> Self {
        Self {
            check,
            held: Held::OfThisDevice(Kept {
                name: String::new(),
                key: PersonKey {
                    scheme: abi::Scheme::MlDsa65,
                    public: public.to_vec(),
                    sealed: Vec::new(),
                },
            }),
        }
    }

    /// The key it signs with, where that is known before the person was asked.
    pub fn key(&self) -> Option<&[u8]> {
        match &self.held {
            Held::OfThisDevice(kept) => Some(&kept.key.public),
            Held::Passkeys(keys) => match keys.as_slice() {
                [only] => Some(only),
                _ => None,
            },
        }
    }

    /// Asks the person, `why` in the question, and signs for them until the signer is let go. The chip asks once and
    /// a passkey once for each signature.
    pub async fn checked(&self, why: &Phrase) -> Result<Arc<dyn Signer>, Unsigned> {
        match &self.held {
            Held::OfThisDevice(kept) => {
                let keys = os().person_keys();
                let none = || Unsigned::NotNow(crate::sentences::this_device_cant_check_its_you);
                let keys = keys.ok_or_else(none)?;
                let why = why.said(os().tongue()).to_string();
                let checked = keys.checked(&kept.key, why).await;
                if matches!(checked, Err(Unchecked::Gone)) {
                    kept.forget().await;
                }
                checked.map_err(Unsigned::from)
            }
            Held::Passkeys(keys) => passkey::signer(keys).await.map_err(Unsigned::NotNow),
        }
    }
}

/// What a view hears, and tells, where the person said yes on the card and nothing signed for them. Their no on the card
/// itself is `consent_refused`, of which a view says nothing.
pub fn refused(why: &Phrase) -> Error {
    said(refusal::NO_CHECK, why)
}

/// Where a person who has no guard here goes instead.
pub fn elsewhere(keys: &[String]) -> Phrase {
    let keys = keys.join(", ");
    phrase!(this_device_cant_check_approve_with, keys)
}

/// The account's guards, asked of whoever is identity on the network.
pub async fn of(client: &RpcClient, seat: &NetworkSeat, account: u64) -> Result<Vec<Key>, Phrase> {
    let identity = client.bound(abi::role::IDENTITY).await;
    let identity = identity.map_err(|error| error.said())?;
    let guards = of_account(client, seat, &identity, account).await;
    guards.map_err(|refusal| noded_client::words::refused(&refusal.message))
}

/// The guard of `account` that signs here, its person checked now, `why` in the question. None where the account has
/// no guard: its everyday key signs then.
pub async fn of_the_person(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    why: &Phrase,
) -> Result<Option<Arc<dyn Signer>>, Phrase> {
    let guards = of(client, seat, account).await?;
    let whose = Whose {
        chain: seat.chain(),
        account,
    };
    match By::of(guards, whose).await? {
        By::TheSeat => Ok(None),
        By::Here(guard) => guard.checked(why).await.map(Some).map_err(Unsigned::said),
        By::Elsewhere(keys) => Err(elsewhere(&keys)),
    }
}

/// Whether `key` is one of the guards of `account`.
pub async fn is_one(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    key: &[u8],
) -> Result<bool, Phrase> {
    let guards = of(client, seat, account).await?;
    Ok(guards.iter().any(|guard| guard.key == key))
}

/// Names this device's own guard beside the others of `account`, `by` one of which is at hand: a device that recovery
/// words speak for approves from then on without them.
pub async fn join_by(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    by: &dyn Signer,
) -> Result<(), Phrase> {
    let whose = Whose {
        chain: seat.chain(),
        account,
    };
    let op = joining(client, seat, whose, Vec::new()).await;
    let op = op.map_err(|refusal| noded_client::words::refused(&refusal.message))?;
    let named = settled(client, seat.network(), by, &op).await;
    named.map(drop).map_err(|unlanded| unlanded.said())
}

fn no_check() -> Error {
    said(
        refusal::NO_CHECK,
        &crate::sentences::this_device_cant_check_its_you,
    )
}

fn unchecked(why: Unchecked) -> Phrase {
    match why {
        Unchecked::Refused | Unchecked::CutShort => phrase!(nobody_was_checked_nothing_signed),
        Unchecked::LockedOut => phrase!(too_many_tries_unlock_this_device),
        Unchecked::Gone => phrase!(faces_or_fingers_here_changed),
        Unchecked::Failed(why) => phrase!(this_device_could_not_check_you, why),
    }
}

/// identity's `AddGuard` of this device's own guard, made where there is none yet, whose person says that it joins.
/// Whoever else signs the op may take days to, so its consent stands until the account's answer to it does.
pub async fn joining(
    client: &RpcClient,
    seat: &NetworkSeat,
    whose: Whose<'_>,
    beside: Vec<Vec<u8>>,
) -> Result<Op, Error> {
    let keys = os().person_keys().ok_or_else(no_check)?;
    let check = keys.check().await.ok_or_else(no_check)?;
    let kept = whose.kept().await;
    let kept = match kept.map_err(|why| said(refusal::NO_CHECK, &why))? {
        Some(kept) => kept,
        None => {
            let made = keys.make().await;
            let made = made.map_err(|why| said(refusal::NO_CHECK, &unchecked(why)))?;
            whose.keep(made).await?
        }
    };
    let guard = Guard {
        check,
        held: Held::OfThisDevice(kept.clone()),
    };
    let key = kept.key;
    let reader = seat.query_signer();
    let generation =
        noded_client::identity::generation(client, seat.network(), &key.public, &*reader).await;
    let admission = identity::Admission {
        network: seat.network().as_bytes().to_vec(),
        scheme: key.scheme,
        generation: generation.map_err(|why| said(refusal::RPC_CLIENT, &why))?,
        key: key.public.clone(),
        account: whose.account,
        expires_at: u64::MAX,
    };
    let signer = guard
        .checked(&phrase!(let_this_device_approve_as_you))
        .await;
    let signer = signer.map_err(|why| refused(&why.said()))?;
    let proof = signer.sign(CONSENT_NAMESPACE, &admission.preimage()).await;
    let proof = proof.map_err(|refusal| refused(&refusal.0))?;
    Ok(Op::AddGuard {
        scheme: key.scheme,
        label: Some(label(check)),
        consent: Consent {
            key: key.public,
            account: whose.account,
            expires_at: admission.expires_at,
            proof,
        },
        beside,
    })
}

/// What the account calls this device's guard, which people read where another device has to sign.
fn label(check: PersonCheck) -> String {
    let device = os().facts().device_label;
    let by = match check {
        PersonCheck::Face => "Face ID",
        PersonCheck::Finger => "Touch ID",
        PersonCheck::Passkey => return identity::PASSKEY_LABEL.to_owned(),
    };
    format!("{device} ({by})")
}

/// The guards of an account, asked of `identity`. One whose code knows of none answers no such query, and holds
/// nothing back from the key that is seated.
pub async fn of_account(
    client: &RpcClient,
    seat: &NetworkSeat,
    identity: &str,
    account: u64,
) -> Result<Vec<Key>, Error> {
    let ask = identity::Query::Guards {
        account,
        page: identity::PageRequest::every(),
    };
    let answer = super::signed_query(
        client,
        super::Layer::Confirmed,
        &*seat.query_signer(),
        seat.network(),
        identity,
        abi::encode(&ask),
    )
    .await;
    let knows_of_none = |refusal: &Error| [INVALID_INPUT, UNSUPPORTED].contains(&&*refusal.code);
    match answer {
        Ok(answer) => match abi::decode(&answer) {
            Ok(identity::Reply::Guards(guards)) => Ok(guards.items),
            _ => Err(Error::new(
                UNEXPECTED_REPLY,
                "identity's guards did not read",
            )),
        },
        Err(refusal) if knows_of_none(&refusal) => Ok(Vec::new()),
        Err(refusal) => Err(refusal),
    }
}

fn said(code: &str, why: &Phrase) -> Error {
    Error::new(code, why.said(os().tongue()).to_string())
}
