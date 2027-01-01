//! The keys of an account that sign only once its person was checked (identity's guards), as this device uses them. It
//! has one of its own, which its security chip gives up to them alone (`contract::PersonKeys`), by a face, a finger or the
//! device's passcode as they chose, kept as a secret by the network and the account it was made for; or it reaches a
//! passkey of the account (`passkey`). What counts is signed by one of them, right after the person's yes
//! (`runtime::kernel`'s `asking`).
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use identity::{CONSENT_NAMESPACE, Consent, Key, Op};
use noded_client::Signer;
use noded_client::identity::{Unlanded, recovery_keys, settled};
use tokio::sync::watch;
use view_wire::Error;
use view_wire::code::{INVALID_INPUT, UNEXPECTED_REPLY, UNSUPPORTED};
use view_wire::methods::{GuardHere, PersonCheck, refusal};

use super::{NetworkSeat, RpcClient, passkey};
use crate::contract::{
    CheckChosen, CheckHere, CheckWay, CheckedKey, PersonKey, Question, Unchecked, os,
};
use crate::locale::Phrase;

pub mod changing;

/// How long this device takes it for the same person once it found them, for what has a card of its own before it signs.
/// What changes who can sign, or how they are checked, asks anew each time (`consent::Signing::changes_keys`). The lock
/// over the iPhone's app stands as long (`phone/ios/Lock.swift`).
pub const STANDS: Duration = Duration::from_secs(5 * 60);
/// For what asks each time.
pub const ANEW: Duration = Duration::ZERO;

/// What signs an op that counts for an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    /// The key seated here, as for any op: the account has no guard.
    TheSeat,
    /// This device, once its person has passed its check.
    Here(Guard),
    /// Keys this device does not have, by what the account calls them. One of its own that it has no way to open now is
    /// not among them.
    Elsewhere(Vec<String>),
}

/// A guard this device signs with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    /// What the person is asked for first.
    pub way: CheckWay,
    /// What else finds them here, where that fails.
    pub others: Vec<CheckWay>,
    /// The account's other guards, by what it calls them.
    pub elsewhere: Vec<String>,
    /// What its maker calls a device of this kind, whose passcode goes by that name.
    pub device: String,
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

/// What a device keeps for an account: a key for each choice of what opens one, and none twice. While one takes the
/// other's place on the account, both are here.
type Keys = Vec<PersonKey>;

/// One key alone, as it was kept while a face or a finger alone opened any.
#[derive(borsh::BorshDeserialize)]
struct KeptBefore {
    scheme: abi::Scheme,
    public: Vec<u8>,
    sealed: Vec<u8>,
}

fn read(kept: &[u8]) -> Result<Keys, String> {
    abi::decode(kept).or_else(|error| {
        let before: KeptBefore = abi::decode(kept).map_err(|_| error.to_string())?;
        let KeptBefore {
            scheme,
            public,
            sealed,
        } = before;
        Ok(vec![PersonKey {
            scheme,
            public,
            sealed,
            by_passcode: false,
        }])
    })
}

impl Kept {
    /// Nothing the chip has no key for is offered as a guard again: Settings then makes a new one.
    async fn forget(&self) {
        let but_this = |kept: Option<Vec<u8>>| {
            let mut keys = match read(kept.as_deref()?) {
                Ok(keys) => keys,
                Err(_) => return kept,
            };
            keys.retain(|key| *key != self.key);
            (!keys.is_empty()).then(|| abi::encode(&keys))
        };
        // one that stays kept is found gone again at the next signature
        let _ = crate::secrets::change(&self.name, but_this).await;
        made().send_replace(());
    }
}

/// Why nothing signed for the person.
#[derive(Debug)]
pub enum Unsigned {
    /// This device did not find them.
    Unfound(Unchecked),
    /// What came of a passkey: a browser doesn't tell whether they turned it down.
    Passkey(Phrase),
}

impl Unsigned {
    /// Whoever was asked said no, or was not them.
    pub fn is_no(&self) -> bool {
        matches!(self, Self::Unfound(Unchecked::Refused | Unchecked::LetBe))
    }

    pub fn said(self) -> Phrase {
        match self {
            Self::Unfound(why) => unchecked(why),
            Self::Passkey(said) => said,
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

    /// The keys made here for it, the newest last. What is kept and does not read is a refusal, never none, which would
    /// have a new key take its place.
    async fn kept(&self) -> Result<Vec<Kept>, Phrase> {
        let name = self.name();
        let kept = crate::secrets::read(&name).await;
        let kept = kept.map_err(|refusal| {
            let why = refusal.sentence();
            phrase!(this_device_could_not_check_you, why)
        })?;
        let Some(kept) = kept else {
            return Ok(Vec::new());
        };
        let keys = read(&kept).map_err(|why| phrase!(this_device_could_not_check_you, why))?;
        let kept = keys.into_iter().map(|key| Kept {
            name: name.clone(),
            key,
        });
        Ok(kept.collect())
    }

    /// A guard this device made for it, as the account would hold it.
    #[cfg(test)]
    pub async fn made_for_test(&self, label: &str) -> Key {
        self.made_to_open(true, label).await
    }

    #[cfg(test)]
    pub async fn made_to_open(&self, by_passcode: bool, label: &str) -> Key {
        let made = os().person_keys().expect("a chip").make(by_passcode).await;
        let key = made.expect("the chip makes a key");
        let Kept { key, .. } = self.keep(key).await.expect("the device keeps it");
        Key {
            scheme: key.scheme,
            key: key.public,
            label: Some(label.into()),
            added_at: 1,
        }
    }

    async fn keep(&self, key: PersonKey) -> Result<Kept, Phrase> {
        let name = self.name();
        let kept = self.kept().await?;
        let mut keys: Keys = kept.into_iter().map(|kept| kept.key).collect();
        keys.retain(|other| other.by_passcode != key.by_passcode);
        keys.push(key.clone());
        let kept = crate::secrets::keep(&name, Some(abi::encode(&keys))).await;
        kept.map_err(|refusal| refusal.sentence())?;
        made().send_replace(());
        Ok(Kept { name, key })
    }
}

/// How this device checks its person now.
async fn now() -> CheckHere {
    match os().person_keys() {
        Some(keys) => keys.now().await,
        None => CheckHere::default(),
    }
}

/// Whether this device has a way of its own to check its person now.
pub async fn checks() -> bool {
    !now().await.ways.is_empty()
}

#[cfg(not(any(test, feature = "test-support")))]
fn made() -> &'static watch::Sender<()> {
    static MADE: OnceLock<watch::Sender<()>> = OnceLock::new();
    MADE.get_or_init(watch::Sender::default)
}

/// A test that holds no person hears itself alone, as it finds nobody: tests run at once in one process, and whoever comes
/// back to a window of one would otherwise wake the windows of every other from a thread that is not theirs.
#[cfg(any(test, feature = "test-support"))]
fn made() -> &'static watch::Sender<()> {
    static MADE: OnceLock<watch::Sender<()>> = OnceLock::new();
    thread_local! {
        static OWN: &'static watch::Sender<()> = Box::leak(Box::default());
    }
    match crate::contract::testing::holds_nobody() {
        true => OWN.with(|made| *made),
        false => MADE.get_or_init(watch::Sender::default),
    }
}

/// The person is back at the app, maybe from the system's settings, where a face or a finger is enrolled or taken off:
/// the app is told of neither.
pub fn look_again() {
    made().send_replace(());
}

/// Moves each time a guard is made here or found gone, each time the person chooses how they are checked, and each time
/// they are back at the app.
pub fn follow() -> watch::Receiver<()> {
    made().subscribe()
}

/// How this device checks its person, and the keys it made for `whose` account. A browser that has nothing of its own for
/// it goes by a passkey.
pub async fn here(whose: Option<Whose<'_>>) -> CheckHere {
    let mut here = now().await;
    if !here.is_by_the_device() && passkey::signs_here() {
        here.ways = vec![CheckWay::Passkey];
        here.chosen.way = CheckWay::Passkey;
        here.is_chosen = true;
        return here;
    }
    if let Some(whose) = whose.filter(|_| here.is_by_the_device()) {
        let kept = whose.kept().await.unwrap_or_default();
        let keys = kept.into_iter().map(|kept| CheckedKey {
            opens: ways_to_open(&here, &kept.key).is_some(),
            by_passcode: kept.key.by_passcode,
            key: kept.key.public,
        });
        here.keys = keys.collect();
    }
    here
}

/// `host.guard`: the newest of the keys this device signs with for its person, one it has a way to open now, and what it
/// asks for, which knows a face, a finger and a passkey alone: a device that checks by its passcode says the key and no
/// way.
pub fn told_to_views(here: CheckHere) -> GuardHere {
    let check = here.ways.iter().find_map(|way| match way {
        CheckWay::Face => Some(PersonCheck::Face),
        CheckWay::Finger => Some(PersonCheck::Finger),
        CheckWay::Passkey => Some(PersonCheck::Passkey),
        CheckWay::Passcode => None,
    });
    let mut signing = here.keys.into_iter().filter(|own| own.opens);
    let key = signing.next_back().map(|own| own.key);
    GuardHere { check, key }
}

pub async fn choose(chosen: CheckChosen) {
    if let Some(keys) = os().person_keys() {
        keys.choose(chosen).await;
        made().send_replace(());
    }
}

/// The ways `here` has of opening a key, what it asks for first and the others.
fn ways_to_open(here: &CheckHere, key: &PersonKey) -> Option<(CheckWay, Vec<CheckWay>)> {
    let opens = |way: &CheckWay| *way != CheckWay::Passcode || key.by_passcode;
    let mut ways: Vec<CheckWay> = here.ways.iter().copied().filter(opens).collect();
    let first = ways.iter().position(|way| *way == here.chosen.way);
    let way = match ways.is_empty() {
        true => return None,
        false => ways.remove(first.unwrap_or_default()),
    };
    // whoever chose the passcode is asked for no face
    ways.retain(|_| way != CheckWay::Passcode);
    Some((way, ways))
}

impl By {
    /// `guards` are the account's, as identity answers them.
    pub async fn of(guards: Vec<Key>, whose: Whose<'_>) -> Result<Self, Phrase> {
        if guards.is_empty() {
            return Ok(Self::TheSeat);
        }
        let here = now().await;
        let own = match here.is_by_the_device() {
            true => whose.kept().await?,
            false => Vec::new(),
        };
        let is_kept = |guard: &Key| own.iter().any(|kept| kept.key.public == guard.key);
        let elsewhere: Vec<String> = (guards.iter())
            .filter(|guard| !is_kept(guard))
            .map(called)
            .collect();
        let is_a_guard = |kept: &Kept| guards.iter().any(|guard| guard.key == kept.key.public);
        let mut own: Vec<Kept> = own
            .iter()
            .filter(|kept| is_a_guard(kept))
            .cloned()
            .collect();
        own.sort_by_key(|kept| kept.key.by_passcode != here.chosen.passcode_approves);
        for kept in own {
            if let Some((way, others)) = ways_to_open(&here, &kept.key) {
                return Ok(Self::Here(Guard {
                    way,
                    others,
                    elsewhere,
                    device: here.device,
                    held: Held::OfThisDevice(kept),
                }));
            }
        }
        let passkeys: Vec<Vec<u8>> = (guards.iter())
            .filter(|guard| identity::is_a_passkey(guard.scheme, guard.label.as_deref()))
            .map(|guard| guard.key.clone())
            .collect();
        if passkey::signs_here() && !passkeys.is_empty() {
            return Ok(Self::Here(Guard {
                way: CheckWay::Passkey,
                others: Vec::new(),
                elsewhere,
                device: here.device,
                held: Held::Passkeys(passkeys),
            }));
        }
        Ok(Self::Elsewhere(elsewhere))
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
    pub fn for_test(way: CheckWay, public: &[u8]) -> Self {
        Self {
            way,
            others: Vec::new(),
            elsewhere: Vec::new(),
            device: "iPhone".into(),
            held: Held::OfThisDevice(Kept {
                name: String::new(),
                key: PersonKey {
                    scheme: abi::Scheme::MlDsa65,
                    public: public.to_vec(),
                    sealed: Vec::new(),
                    by_passcode: true,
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

    /// This one, its person asked for `way` first.
    pub fn by(&self, way: CheckWay) -> Self {
        Self {
            way,
            ..self.clone()
        }
    }

    /// Asks the person, `why` in the question, unless this device found them within `stands`, and signs for them until
    /// the signer is let go. The chip asks once, and a passkey once for each signature.
    pub async fn checked(
        &self,
        why: &Phrase,
        stands: Duration,
    ) -> Result<Arc<dyn Signer>, Unsigned> {
        match &self.held {
            Held::OfThisDevice(kept) => {
                let keys = os().person_keys();
                let none = || Unsigned::Passkey(crate::sentences::this_device_cant_check_its_you);
                let keys = keys.ok_or_else(none)?;
                let question = Question {
                    why: why.said(os().tongue()).to_string(),
                    by_passcode: self.way == CheckWay::Passcode,
                    stands,
                };
                let checked = keys.checked(&kept.key, question).await;
                if matches!(checked, Err(Unchecked::Gone)) {
                    kept.forget().await;
                }
                checked.map_err(Unsigned::Unfound)
            }
            Held::Passkeys(keys) => {
                // it asks as it signs
                passkey::signer(keys).await.map_err(Unsigned::Passkey)
            }
        }
    }
}

/// What a view hears, and tells, where the person said yes on the card and nothing signed for them. Their no on the card
/// itself is `consent_refused`, of which a view says nothing.
pub fn refused(why: &Phrase) -> Error {
    said(refusal::NO_CHECK, why)
}

/// Where a person who has no guard here goes instead. Recovery words approve nothing themselves: they let a device in
/// that does.
pub fn elsewhere(keys: &[String]) -> Phrase {
    let devices: Vec<&str> = asked_there(keys).into_iter().map(String::as_str).collect();
    match devices.is_empty() {
        true => phrase!(this_device_cant_check_words_let_in),
        false => phrase!(
            this_device_cant_check_approve_with,
            keys = devices.join(", ")
        ),
    }
}

/// The devices among `keys` that sign what is asked of them there: recovery words are on paper.
pub fn asked_there(keys: &[String]) -> Vec<&String> {
    let on_a_device = |key: &&String| key.as_str() != identity::RECOVERY_KEY_LABEL;
    keys.iter().filter(on_a_device).collect()
}

/// The one of `devices` by its name, where there is one and the account names it: a passkey's name says nothing of the
/// device it is on.
pub fn named_alone<'a>(devices: &[&'a String]) -> Option<&'a str> {
    match devices {
        [device] => Some(device.as_str()).filter(|name| *name != identity::PASSKEY_LABEL),
        _ => None,
    }
}

/// The account's guards, asked of whoever is identity on the network.
pub async fn of(client: &RpcClient, seat: &NetworkSeat, account: u64) -> Result<Vec<Key>, Phrase> {
    read_by(client, seat, account, &*seat.query_signer()).await
}

pub(super) async fn read_by(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    reader: &dyn Signer,
) -> Result<Vec<Key>, Phrase> {
    let identity = client.bound(abi::role::IDENTITY).await;
    let identity = identity.map_err(|error| error.said())?;
    let guards = known(client, (seat.network(), &identity), account, reader).await;
    let guards = guards.map(Option::unwrap_or_default);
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
        By::Here(guard) => {
            let signer = guard.checked(why, ANEW).await;
            signer.map(Some).map_err(Unsigned::said)
        }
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
    let joining = joining(client, seat, whose, Vec::new(), None, ANEW).await;
    let joining = joining.map_err(|unmade| unmade.why)?;
    let named = settled(client, seat.network(), by, &joining.op).await;
    joining.came(named).await
}

/// Why this device has no guard on its way to the account. Most often it is the device that says so, no network.
#[derive(Debug)]
pub struct Unmade {
    /// What a view hears beside it.
    code: &'static str,
    pub why: Phrase,
}

impl Unmade {
    pub fn told(&self) -> Error {
        said(self.code, &self.why)
    }
}

/// The person was not checked here, or can't be.
impl From<Phrase> for Unmade {
    fn from(why: Phrase) -> Self {
        Self {
            code: refusal::NO_CHECK,
            why,
        }
    }
}

fn no_check() -> Unmade {
    crate::sentences::this_device_cant_check_its_you.into()
}

fn unchecked(why: Unchecked) -> Phrase {
    match why {
        Unchecked::Refused | Unchecked::LetBe | Unchecked::CutShort => {
            phrase!(nobody_was_checked_nothing_done)
        }
        Unchecked::LockedOut => phrase!(too_many_tries_unlock_this_device),
        Unchecked::Gone => phrase!(faces_or_fingers_here_changed),
        Unchecked::Failed(why) => phrase!(this_device_could_not_check_you, why),
    }
}

/// This device's own guard on its way to the account, and the op of identity's that names it one there.
pub struct Joining {
    pub op: Op,
    kept: Kept,
    is_new: bool,
}

impl Joining {
    /// A key that never got to the account is kept no longer. One that may have signs for it already, and stays.
    async fn came(self, landed: Result<Vec<u8>, Unlanded>) -> Result<(), Phrase> {
        let Err(unlanded) = landed else {
            return Ok(());
        };
        let may_be_there = matches!(unlanded, Unlanded::Unknown(_));
        if self.is_new && !may_be_there {
            self.kept.forget().await;
        }
        Err(unlanded.said())
    }
}

/// This device's own guard, of the kind that `chosen` takes, made where there is none yet, and identity's `AddGuard` of
/// it, which its person says yes to. Whoever else signs the op may take days to, so that yes stands until the account's
/// answer to it does.
pub async fn joining(
    client: &RpcClient,
    seat: &NetworkSeat,
    whose: Whose<'_>,
    beside: Vec<Vec<u8>>,
    chosen: Option<&CheckChosen>,
    stands: Duration,
) -> Result<Joining, Unmade> {
    let keys = os().person_keys().ok_or_else(no_check)?;
    let mut here = keys.now().await;
    if let Some(chosen) = chosen {
        here.chosen = chosen.clone();
    }
    let by_passcode = here.chosen.passcode_approves;
    let mut kept = whose.kept().await?.into_iter();
    let held = kept.find(|kept| kept.key.by_passcode == by_passcode);
    let is_new = held.is_none();
    let kept = match held {
        Some(kept) => kept,
        None if here.ways.is_empty() => return Err(no_check()),
        None => {
            let made = keys.make(by_passcode).await.map_err(unchecked)?;
            whose.keep(made).await?
        }
    };
    match consented(client, seat, whose.account, &here, &kept, stands).await {
        Ok(consent) => Ok(Joining {
            op: Op::AddGuard {
                scheme: kept.key.scheme,
                label: Some(label(&here)),
                consent,
                beside,
            },
            kept,
            is_new,
        }),
        Err(unmade) => {
            if is_new {
                kept.forget().await;
            }
            Err(unmade)
        }
    }
}

/// The yes of `kept`'s person to its being a guard of `account`.
async fn consented(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    here: &CheckHere,
    kept: &Kept,
    stands: Duration,
) -> Result<Consent, Unmade> {
    let (way, others) = ways_to_open(here, &kept.key).ok_or_else(no_check)?;
    let guard = Guard {
        way,
        others,
        elsewhere: Vec::new(),
        device: here.device.clone(),
        held: Held::OfThisDevice(kept.clone()),
    };
    let (scheme, key) = (kept.key.scheme, kept.key.public.clone());
    let reader = seat.query_signer();
    let generation =
        noded_client::identity::generation(client, seat.network(), &key, &*reader).await;
    let admission = identity::Admission {
        network: seat.network().as_bytes().to_vec(),
        scheme,
        generation: generation.map_err(|why| Unmade {
            code: refusal::RPC_CLIENT,
            why,
        })?,
        key: key.clone(),
        account,
        expires_at: u64::MAX,
    };
    let signer = guard
        .checked(&phrase!(let_this_device_approve_as_you), stands)
        .await;
    let signer = signer.map_err(Unsigned::said)?;
    let proof = signer.sign(CONSENT_NAMESPACE, &admission.preimage()).await;
    Ok(Consent {
        key,
        account,
        expires_at: admission.expires_at,
        proof: proof.map_err(|refusal| refusal.0)?,
    })
}

/// What the account calls this device's guard, which people read where another device has to sign. Where the passcode
/// opens it too, it is the device's own name alone, which stays true whatever way they turn to.
fn label(here: &CheckHere) -> String {
    match here.chosen.way.name() {
        Some(name) if !here.chosen.passcode_approves => format!("{} ({name})", here.device),
        _ => here.device.clone(),
    }
}

/// The guards of an account, asked of `identity`. One whose code knows of none holds nothing back from the key that is
/// seated.
pub async fn of_account(
    client: &RpcClient,
    seat: &NetworkSeat,
    identity: &str,
    account: u64,
) -> Result<Vec<Key>, Error> {
    let reader = seat.query_signer();
    let known = known(client, (seat.network(), identity), account, &*reader).await;
    known.map(Option::unwrap_or_default)
}

/// The guards of an account, none where the code of `identity` knows of no such keys.
async fn known(
    client: &RpcClient,
    (network, identity): (&str, &str),
    account: u64,
    reader: &dyn Signer,
) -> Result<Option<Vec<Key>>, Error> {
    let ask = identity::Query::Guards {
        account,
        page: identity::PageRequest::every(),
    };
    let answer = super::signed_query(
        client,
        super::Layer::Confirmed,
        reader,
        network,
        identity,
        abi::encode(&ask),
    )
    .await;
    let knows_of_none = |refusal: &Error| [INVALID_INPUT, UNSUPPORTED].contains(&&*refusal.code);
    match answer {
        Ok(answer) => match abi::decode(&answer) {
            Ok(identity::Reply::Guards(mut guards)) => {
                name_words(client, network, account, reader, &mut guards.items).await;
                Ok(Some(guards.items))
            }
            _ => Err(Error::new(
                UNEXPECTED_REPLY,
                "identity's guards did not read",
            )),
        },
        Err(refusal) if knows_of_none(&refusal) => Ok(None),
        Err(refusal) => Err(refusal),
    }
}

/// Recovery words a network was founded with have no name on the account, and go by the one the app gives those it makes.
async fn name_words(
    client: &RpcClient,
    network: &str,
    account: u64,
    reader: &dyn Signer,
    guards: &mut [Key],
) {
    if guards.iter().all(|guard| guard.label.is_some()) {
        return;
    }
    let words = recovery_keys(client, network, account, reader).await;
    // a name is all that is missing where they can't be read
    let words = words.ok().flatten().unwrap_or_default();
    let unnamed = guards.iter_mut().filter(|guard| guard.label.is_none());
    for guard in unnamed.filter(|guard| words.iter().any(|words| words.key == guard.key)) {
        guard.label = Some(identity::RECOVERY_KEY_LABEL.into());
    }
}

fn said(code: &str, why: &Phrase) -> Error {
    Error::new(code, why.said(os().tongue()).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_are_told_of_no_key_that_nothing_here_opens() {
        let told = |opens: [bool; 2]| {
            let own = |(key, opens)| CheckedKey {
                key: vec![key],
                by_passcode: opens,
                opens,
            };
            let keys = [1, 2].into_iter().zip(opens).map(own).collect();
            told_to_views(CheckHere {
                keys,
                ..CheckHere::default()
            })
        };
        assert_eq!(told([true, true]).key, Some(vec![2]), "the newest");
        assert_eq!(told([true, false]).key, Some(vec![1]));
        assert_eq!(told([false, false]).key, None);
    }

    #[test]
    fn a_key_kept_from_before_the_passcode_reads_as_one_a_face_or_a_finger_alone_opens() {
        let key = PersonKey {
            scheme: abi::Scheme::MlDsa65,
            public: vec![7; 1952],
            sealed: vec![8; 200],
            by_passcode: false,
        };
        let before = abi::encode(&(key.scheme, key.public.clone(), key.sealed.clone()));
        assert_eq!(read(&before), Ok(vec![key.clone()]));
        let by_passcode = PersonKey {
            by_passcode: true,
            ..key.clone()
        };
        let both = vec![key, by_passcode];
        assert_eq!(read(&abi::encode(&both)), Ok(both));
        assert!(read(&[1]).is_err());
    }
}
