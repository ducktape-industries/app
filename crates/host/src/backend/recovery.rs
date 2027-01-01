//! A recovery key: an extra key on the account whose only copy is its words on paper. They are made from a device on
//! the account, typed on a new device to consent to its key and open the account's old messages, or typed once more
//! on a device of the account for what words made earlier do not do yet (`Retype`), or to let that device approve.

use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::ed25519;
use ducktape_locale::{Phrase, phrase};
use std::collections::BTreeMap;

use identity::{CONSENT_NAMESPACE, Consent, Key, Op, Query, RecoveryKey, Reply};
use mls_keys::recovery::{Opened, SCHEME, SECRET};
use noded_client::Signer;
use noded_client::hex::hex_encode;
use noded_client::identity::{
    Unlanded, account_by_number, admission, ask, recovery_keys, recovery_seals, settled,
};
use zeroize::Zeroizing;

use super::guard::{self, By, Unsigned, Whose};
use super::identity::{named, settled_seated};
use super::{NetworkSeat, RecoveryWords, Retype, RpcClient, ShownWords};
use crate::contract::KeyRefusal;
use crate::secrets::{self, Owner};

mod account_key;
#[cfg(feature = "reach")]
mod noted;
pub mod typed;

const LABEL: &str = identity::RECOVERY_KEY_LABEL;

/// All that the words unsealed: the archive keys of each program's device group, and the account's own key.
#[derive(Debug, Default, PartialEq, Eq)]
struct Unsealed {
    archives: BTreeMap<String, Vec<Opened>>,
    account_key: Option<account_key::Left>,
}

impl Unsealed {
    /// What is kept of it on this device for `signer`, each under the name its program's view reads.
    fn kept(&self, chain: &str, signer: &str) -> Vec<(String, Vec<u8>)> {
        let archives = self.archives.iter().map(|(program, archives)| {
            let owner = Owner {
                chain,
                signer,
                program,
            };
            (owner.named(SECRET), abi::encode(archives))
        });
        let account_key = self.account_key.iter().map(|left| left.kept(chain, signer));
        archives.chain(account_key).collect()
    }
}

pub fn new_recovery_phrase() -> String {
    keystore::userkey::new_words()
}

pub fn is_a_recovery_phrase(phrase: &str) -> bool {
    keystore::userkey::seed_of_mnemonic(phrase).is_ok()
}

pub fn not_a_recovery_phrase(phrase: &str) -> Phrase {
    typed::not_together(phrase.split_whitespace().count())
}

fn no_key() -> Phrase {
    phrase!(those_words_make_no_key)
}

/// The keys one phrase holds: the ML-DSA-65 key it makes now, the ed25519 key it made before, and the one that opens
/// what the account's devices sealed to it.
struct Words {
    moved: mldsa::SigningKey,
    classical: ed25519::PrivateKey,
    opens: mls_keys::recovery::Words,
}

fn words_of_phrase(phrase: &str) -> Result<Words, Phrase> {
    let seed =
        keystore::userkey::seed_of_mnemonic(phrase).map_err(|_| not_a_recovery_phrase(phrase))?;
    let classical = ed25519::PrivateKey::decode(Copying(seed.as_slice())).map_err(|_| no_key())?;
    Ok(Words {
        moved: mldsa::SigningKey::from_seed(&seed),
        opens: mls_keys::recovery::Words::of(&seed),
        classical,
    })
}

async fn account_of(
    client: &RpcClient,
    seat: &NetworkSeat,
    key: Vec<u8>,
) -> Result<Option<u64>, Phrase> {
    match ask(
        client,
        seat.network(),
        Query::OfKey { key },
        &*seat.query_signer(),
    )
    .await?
    {
        Reply::Number(number) => Ok(number),
        _ => Err(noded_client::words::misanswered("identity", seat.network())),
    }
}

fn left_to_do(keys: &[Key], opening: Option<&[RecoveryKey]>, moved: bool) -> Option<Retype> {
    let mut words = keys
        .iter()
        .filter(|key| key.label.as_deref() == Some(LABEL));
    let Some(opening) = opening else {
        let classical = words.any(|key| key.scheme == abi::Scheme::Ed25519);
        return (moved && classical).then_some(Retype::Move);
    };
    let closed = words.any(|key| !opening.iter().any(|published| published.key == key.key));
    closed.then_some(Retype::OpenMessages)
}

fn is_moved(seat: &NetworkSeat) -> Result<bool, Phrase> {
    let scheme = seat.seated_scheme().map_err(|refusal| refusal.0)?;
    Ok(scheme == abi::Scheme::MlDsa65)
}

pub async fn recovery_words(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
) -> Result<RecoveryWords, Phrase> {
    let (network, signer) = (seat.network(), seat.query_signer());
    let held = account_by_number(client, network, account, &*signer).await?;
    let opening = recovery_keys(client, network, account, &*signer).await?;
    Ok(RecoveryWords {
        open_messages: opening.is_some(),
        retype: left_to_do(held.keys(), opening.as_deref(), is_moved(seat)?),
    })
}

async fn device_account(
    client: &RpcClient,
    seat: &NetworkSeat,
) -> Result<(super::Seated, u64), Phrase> {
    let device = seat.seated_signer().map_err(|refusal| refusal.0)?;
    let account = account_of(client, seat, device.public_key())
        .await?
        .ok_or(phrase!(this_devices_key_holds_no))?;
    Ok((device, account))
}

struct Seated {
    moved: Option<u64>,
    classical: Option<u64>,
}

impl Seated {
    async fn read(client: &RpcClient, seat: &NetworkSeat, words: &Words) -> Result<Self, Phrase> {
        Ok(Self {
            moved: account_of(client, seat, Signer::public_key(&words.moved)).await?,
            classical: account_of(client, seat, Signer::public_key(&words.classical)).await?,
        })
    }

    fn on(&self, account: u64) -> bool {
        [self.moved, self.classical].contains(&Some(account))
    }

    fn standing<'a>(&self, words: &'a Words) -> Option<(&'a dyn Signer, u64)> {
        let moved: &dyn Signer = &words.moved;
        let classical: &dyn Signer = &words.classical;
        let moved = self.moved.map(|account| (moved, account));
        moved.or_else(|| self.classical.map(|account| (classical, account)))
    }
}

fn shown_slot(chain: &str, account: u64) -> String {
    let chain = crate::runtime::escaped(chain);
    format!("host-secret:recovery-words:{chain}:{account}")
}

fn words_in(kept: Option<Vec<u8>>) -> Vec<Zeroizing<String>> {
    let kept = Zeroizing::new(kept.unwrap_or_default());
    let lines = String::from_utf8_lossy(&kept);
    let words = lines.lines().map(str::to_owned);
    words.map(Zeroizing::new).collect()
}

async fn change_shown(slot: &str, change: impl FnOnce(&mut Vec<Zeroizing<String>>)) {
    let changed = secrets::change(slot, |kept| {
        let mut words = words_in(kept);
        change(&mut words);
        let lines: Vec<&str> = words.iter().map(|words| words.as_str()).collect();
        (!lines.is_empty()).then(|| lines.join("\n").into_bytes())
    });
    if let Err(refused) = changed.await {
        unkept(refused);
    }
}

fn unkept(refused: KeyRefusal) {
    let why = refused.sentence();
    let why = why.english();
    tracing::info!(target: "ducktape::app", %why, "recovery words shown here are known to this run alone");
}

pub async fn keep_shown(chain: &str, account: u64, shown: &Zeroizing<String>) {
    let keeps = |words: &mut Vec<Zeroizing<String>>| {
        if !words.contains(shown) {
            words.push(shown.clone());
        }
    };
    change_shown(&shown_slot(chain, account), keeps).await;
}

/// Why words are not on the account.
enum Unadded {
    /// The network did not say, so they are tried again.
    Waits(Phrase),
    /// This device checks its person before it lets them in, and asks for that at a press alone.
    ForAPress(Phrase),
    /// The network turned them down, or whoever has to let them in did, or nobody here can.
    Never(Phrase),
}

impl Unadded {
    fn said(self) -> Phrase {
        let (Self::Waits(said) | Self::ForAPress(said) | Self::Never(said)) = self;
        said
    }

    /// What `unlanded` means for words whose person was asked: nobody asks them again but they themselves.
    fn once_asked(unlanded: Unlanded) -> Self {
        match Self::from(unlanded) {
            Self::Waits(said) => Self::ForAPress(said),
            over => over,
        }
    }
}

impl From<Unsigned> for Unadded {
    fn from(unsigned: Unsigned) -> Self {
        match unsigned.is_no() {
            true => Self::Never(unsigned.said()),
            false => Self::ForAPress(unsigned.said()),
        }
    }
}

impl From<Unlanded> for Unadded {
    fn from(unlanded: Unlanded) -> Self {
        match unlanded {
            Unlanded::Refused(_) => Self::Never(unlanded.said()),
            Unlanded::Unsent(said) | Unlanded::Unknown(said) => Self::Waits(said),
        }
    }
}

/// `pressed`: the person is there and just asked for it, so this device may check that it is them.
pub async fn add_shown(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    shown: Option<Zeroizing<String>>,
    pressed: bool,
) -> ShownWords {
    let slot = shown_slot(seat.chain(), account);
    let kept = secrets::read(&slot).await.unwrap_or_else(|refused| {
        unkept(refused);
        None
    });
    let mut words = words_in(kept);
    let only_here = shown.filter(|shown| !words.contains(shown));
    words.extend(only_here);
    let mut became = ShownWords::default();
    for phrase in words {
        let added = match add_recovery_key(client, seat, account, &phrase, pressed).await {
            Ok(()) => Ok(()),
            Err(Unadded::Never(why)) => Err(why),
            Err(Unadded::Waits(why)) => {
                became.waits = Some(why);
                continue;
            }
            Err(Unadded::ForAPress(why)) => {
                became.for_a_press = Some(why);
                continue;
            }
        };
        change_shown(&slot, |words| words.retain(|kept| *kept != phrase)).await;
        became.settled.push((phrase, added));
    }
    became
}

async fn add_recovery_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    phrase: &str,
    pressed: bool,
) -> Result<(), Unadded> {
    let words = words_of_phrase(phrase).map_err(Unadded::Waits)?;
    let device = device_account(client, seat).await;
    let (device, on) = device.map_err(Unadded::Waits)?;
    if on != account {
        return Err(Unadded::Waits(phrase!(this_device_is_on_another_account)));
    }
    let seated = Seated::read(client, seat, &words).await;
    let seated = seated.map_err(Unadded::Waits)?;
    settle(client, seat, (device, account), &words, seated, pressed).await
}

pub async fn retype_recovery_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    phrase: &str,
) -> Result<(), Phrase> {
    let words = words_of_phrase(phrase)?;
    let (device, account) = device_account(client, seat).await?;
    let seated = Seated::read(client, seat, &words).await?;
    if !seated.on(account) {
        return Err(phrase!(those_arent_this_accounts_recovery));
    }
    settle(client, seat, (device, account), &words, seated, true)
        .await
        .map_err(Unadded::said)
}

/// Lets this device, on the account already, approve as its person, which the words say as one of its guards.
pub async fn approve_here(
    client: &RpcClient,
    seat: &NetworkSeat,
    phrase: &str,
) -> Result<(), Phrase> {
    let words = words_of_phrase(phrase)?;
    let (_, account) = device_account(client, seat).await?;
    let seated = Seated::read(client, seat, &words).await?;
    let recovery: &dyn Signer = match seated.moved == Some(account) {
        true => &words.moved,
        false => &words.classical,
    };
    if !seated.on(account) {
        return Err(phrase!(those_arent_this_accounts_recovery));
    }
    if !guard::is_one(client, seat, account, &recovery.public_key()).await? {
        return Err(phrase!(those_words_do_not_approve));
    }
    guard::join_by(client, seat, account, recovery).await
}

#[derive(Debug, PartialEq, Eq)]
struct Steps {
    adds: Option<abi::Scheme>,
    removes_classical: bool,
}

fn steps(seated: &Seated, account: u64, opens_messages: bool, device_moved: bool) -> Steps {
    let (moved, classical) = (
        seated.moved == Some(account),
        seated.classical == Some(account),
    );
    if moved || opens_messages || device_moved {
        return Steps {
            adds: (!moved).then_some(abi::Scheme::MlDsa65),
            removes_classical: classical,
        };
    }
    Steps {
        adds: (!classical).then_some(abi::Scheme::Ed25519),
        removes_classical: false,
    }
}

async fn settle(
    client: &RpcClient,
    seat: &NetworkSeat,
    (device, account): (super::Seated, u64),
    words: &Words,
    seated: Seated,
    pressed: bool,
) -> Result<(), Unadded> {
    let network = seat.network();
    let opening = recovery_keys(client, network, account, &device).await;
    let opening = opening.map_err(Unadded::Waits)?;
    let moved = device.scheme() == abi::Scheme::MlDsa65;
    let steps = steps(&seated, account, opening.is_some(), moved);
    steps
        .prepare(
            client,
            seat,
            (&device, account),
            words,
            opening.as_deref(),
            pressed,
        )
        .await?;
    steps.finish(client, network, account, words).await
}

impl Steps {
    async fn prepare(
        &self,
        client: &RpcClient,
        seat: &NetworkSeat,
        (by, account): (&dyn Signer, u64),
        words: &Words,
        opening: Option<&[RecoveryKey]>,
        pressed: bool,
    ) -> Result<(), Unadded> {
        let adds: Option<&dyn Signer> = match self.adds {
            Some(abi::Scheme::MlDsa65) => Some(&words.moved),
            Some(_) => Some(&words.classical),
            None => None,
        };
        if let Some(adds) = adds {
            let guards = guard::read_by(client, seat, account, by).await;
            let guards = guards.map_err(Unadded::Waits)?;
            let classical = Signer::public_key(&words.classical);
            let let_in_by_themselves = guards.iter().any(|guard| guard.key == classical);
            if let_in_by_themselves {
                add_guarding(client, seat, account, adds, &words.classical).await?;
            } else {
                let whose = Whose {
                    chain: seat.chain(),
                    account,
                };
                match By::of(guards, whose).await.map_err(Unadded::ForAPress)? {
                    By::TheSeat => add_words(client, seat, account, adds, by).await?,
                    By::Here(_) if !pressed => {
                        return Err(Unadded::ForAPress(phrase!(
                            this_device_checks_its_you_first
                        )));
                    }
                    By::Here(guard) => {
                        let why = phrase!(add_your_recovery_words);
                        let signer = guard.checked(&why, guard::ANEW).await?;
                        let added = add_guarding(client, seat, account, adds, &*signer).await;
                        added.map_err(Unadded::once_asked)?;
                    }
                    By::Elsewhere(keys) => return Err(Unadded::Never(guard::elsewhere(&keys))),
                }
            }
        }
        if let Some(known) = opening {
            publish(client, seat.network(), words, known).await?;
        }
        Ok(())
    }

    async fn finish(
        &self,
        client: &RpcClient,
        network: &str,
        account: u64,
        words: &Words,
    ) -> Result<(), Unadded> {
        if self.removes_classical {
            let remove = Op::RemoveKey {
                account,
                key: Signer::public_key(&words.classical),
            };
            settled(client, network, &words.classical, &remove).await?;
        }
        Ok(())
    }
}

async fn publish(
    client: &RpcClient,
    network: &str,
    words: &Words,
    known: &[RecoveryKey],
) -> Result<(), Unlanded> {
    let (key, sealing_key) = (Signer::public_key(&words.moved), words.opens.sealing_key());
    let mut known = known.iter();
    if known.any(|published| published.key == key && published.sealing_key == sealing_key) {
        return Ok(());
    }
    let publish = Op::PublishRecoveryKey {
        scheme: SCHEME.into(),
        sealing_key,
    };
    settled(client, network, &words.moved, &publish)
        .await
        .map(drop)
}

async fn add_words(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    recovery: &dyn Signer,
    by: &dyn Signer,
) -> Result<(), Unlanded> {
    let held = || account_of(client, seat, recovery.public_key());
    let add = async {
        let consent = consented(client, seat, account, recovery, by).await;
        let add = Op::AddKey {
            scheme: recovery.scheme(),
            label: Some(LABEL.into()),
            consent: consent.map_err(Unlanded::Unsent)?,
        };
        settled(client, seat.network(), recovery, &add)
            .await
            .map(drop)
    };
    added(account, held, add).await
}

/// [`add_words`] on an account that has guards, `guard` one of them: words that let nobody approve would leave their
/// person out once the device that does is lost, so they are a guard too.
async fn add_guarding(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    recovery: &dyn Signer,
    guard: &dyn Signer,
) -> Result<(), Unlanded> {
    let held = || account_of(client, seat, recovery.public_key());
    let add = async {
        let consent = consented(client, seat, account, recovery, recovery).await;
        let add = Op::AddGuard {
            scheme: recovery.scheme(),
            label: Some(LABEL.into()),
            consent: consent.map_err(Unlanded::Unsent)?,
            beside: Vec::new(),
        };
        settled(client, seat.network(), guard, &add).await.map(drop)
    };
    added(account, held, add).await
}

async fn consented(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    entering: &dyn Signer,
    by: &dyn Signer,
) -> Result<Consent, Phrase> {
    let reader = seat.query_signer();
    let admission = admission(
        client,
        seat.network(),
        entering.scheme(),
        entering.public_key(),
        account,
        &*reader,
    );
    let admission = admission.await?;
    let proof = by.sign(CONSENT_NAMESPACE, &admission.preimage()).await;
    Ok(Consent {
        key: by.public_key(),
        account,
        expires_at: admission.expires_at,
        proof: proof.map_err(|refused| refused.0)?,
    })
}

async fn added<H>(
    account: u64,
    held: impl Fn() -> H,
    add: impl Future<Output = Result<(), Unlanded>>,
) -> Result<(), Unlanded>
where
    H: Future<Output = Result<Option<u64>, Phrase>>,
{
    let Err(refused) = add.await else {
        return Ok(());
    };
    match held().await {
        Ok(Some(holder)) if holder == account => Ok(()),
        _ => Err(refused),
    }
}

pub async fn join_with_recovery_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    phrase: &str,
) -> Result<Option<(u64, String)>, Phrase> {
    let words = words_of_phrase(phrase)?;
    let network = seat.network();
    let seated = Seated::read(client, seat, &words).await?;
    let Some((recovery, account)) = seated.standing(&words) else {
        return Err(phrase!(no_account_on_network_has, network));
    };
    let signer = seat.seated_signer().map_err(|refusal| refusal.0)?;
    let device = signer.public_key();
    let on = account_of(client, seat, device.clone()).await?;
    if on.is_some_and(|on| on != account) {
        return Err(phrase!(this_device_is_on_another, network));
    }
    let whose = (account, recovery);
    let seals = recovery_seals(client, network, recovery.public_key(), recovery).await?;
    let unsealed = Unsealed {
        archives: words.opens.open(seat.chain(), account, &seals),
        account_key: account_key::left(client, seat, whose, &words.opens).await?,
    };
    #[cfg(feature = "reach")]
    let unsealed = noted::borne_out(client, seat, whose, unsealed).await?;
    let opening = recovery_keys(client, network, account, recovery).await?;
    let moved = signer.scheme() == abi::Scheme::MlDsa65;
    let steps = steps(&seated, account, opening.is_some(), moved);
    let before_joining = on.is_none() && opening.is_some();
    let recovery: &dyn Signer = if before_joining {
        steps
            .prepare(
                client,
                seat,
                (recovery, account),
                &words,
                opening.as_deref(),
                true,
            )
            .await
            .map_err(Unadded::said)?;
        &words.moved
    } else {
        recovery
    };
    let kept = unsealed.kept(seat.chain(), &hex_encode(&device));
    keep(&kept).await?;
    let joined = match on {
        None => add_device(client, seat, &signer, account, recovery).await,
        Some(_) => Ok(()),
    };
    if let Err(unlanded) = joined {
        let on = account_of(client, seat, device.clone()).await;
        match ended(&unlanded, &on, account) {
            Ended::Joined => {}
            Ended::Refused => {
                forget(&kept).await;
                return Err(unlanded.said());
            }
            Ended::Unknown => return Err(unlanded.said()),
        }
    }
    let approves = async {
        let signs = guard::is_one(client, seat, account, &recovery.public_key()).await?;
        match signs && guard::checks().await {
            true => guard::join_by(client, seat, account, recovery).await,
            false => Ok(()),
        }
    };
    if let Err(error) = approves.await {
        let error = error.english();
        tracing::info!(target: "ducktape::app", %error, "this device approves nothing as its person yet");
    }
    let finish = async {
        if !before_joining {
            steps
                .prepare(
                    client,
                    seat,
                    (&signer, account),
                    &words,
                    opening.as_deref(),
                    true,
                )
                .await?;
        }
        steps.finish(client, network, account, &words).await
    };
    if let Err(error) = finish.await {
        let error = error.said().english();
        tracing::info!(target: "ducktape::app", %error, "the recovery words typed still have a step left on the account");
    }
    Ok(named(client, seat, account).await)
}

async fn add_device(
    client: &RpcClient,
    seat: &NetworkSeat,
    device: &dyn Signer,
    account: u64,
    recovery: &dyn Signer,
) -> Result<(), Unlanded> {
    let consent = consented(client, seat, account, device, recovery).await;
    let add = Op::AddKey {
        scheme: device.scheme(),
        label: Some(crate::contract::os().facts().device_label.into()),
        consent: consent.map_err(Unlanded::Unsent)?,
    };
    settled_seated(client, seat, &add).await.map(drop)
}

#[derive(Debug, PartialEq, Eq)]
enum Ended {
    Joined,
    Refused,
    Unknown,
}

fn ended(unlanded: &Unlanded, on: &Result<Option<u64>, Phrase>, account: u64) -> Ended {
    match (unlanded, on) {
        (_, Ok(Some(on))) if *on == account => Ended::Joined,
        (Unlanded::Refused(_) | Unlanded::Unsent(_), Ok(_)) => Ended::Refused,
        _ => Ended::Unknown,
    }
}

async fn keep(unsealed: &[(String, Vec<u8>)]) -> Result<(), Phrase> {
    for (name, secret) in unsealed {
        match secrets::keep(name, Some(secret.clone())).await {
            Ok(()) => {}
            Err(KeyRefusal::NoStore(why)) => {
                let why = why.english();
                tracing::info!(target: "ducktape::app", %why, "old messages stay closed here");
                return Ok(());
            }
            Err(refused) => return Err(refused.sentence()),
        }
    }
    Ok(())
}

async fn forget(unsealed: &[(String, Vec<u8>)]) {
    for (name, _) in unsealed {
        if let Err(refused) = secrets::keep(name, None).await {
            let why = refused.sentence();
            let why = why.english();
            tracing::info!(target: "ducktape::app", %why, "opened keys of a refused join stay");
        }
    }
}

#[cfg(test)]
mod join_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use noded_client::join;

    #[test]
    fn a_recovery_phrase_makes_the_same_two_keys_and_fingerprints_are_short() {
        let phrase = new_recovery_phrase();
        assert_eq!(phrase.split_whitespace().count(), 12);
        assert!(is_a_recovery_phrase(&phrase));
        let (a, b) = (
            words_of_phrase(&phrase).unwrap(),
            words_of_phrase(&phrase).unwrap(),
        );
        assert_eq!(Signer::public_key(&a.moved), Signer::public_key(&b.moved));
        assert_eq!(
            Signer::public_key(&a.classical),
            Signer::public_key(&b.classical)
        );
        assert_eq!(Signer::public_key(&a.moved).len(), mldsa::PUBLIC_KEY_LEN);
        assert_eq!(Signer::scheme(&a.moved), abi::Scheme::MlDsa65);
        assert!(words_of_phrase("not words").is_err());
        assert!(!is_a_recovery_phrase("not words"));
        assert_eq!(join::fingerprint(&Signer::public_key(&a.moved)).len(), 9);
    }

    #[tokio::test]
    async fn words_whose_answer_was_lost_are_added_once_the_account_holds_them_and_never_on_another()
     {
        let refused = || Err(Unlanded::Unknown(Phrase::as_is("spent")));
        let tries = async |holder: Option<u64>, add: Result<(), Unlanded>| {
            let held = || std::future::ready(Ok(holder));
            added(7, held, std::future::ready(add)).await
        };
        assert_eq!(tries(None, Ok(())).await, Ok(()));
        assert_eq!(tries(Some(7), refused()).await, Ok(()), "landed after all");
        assert_eq!(tries(None, refused()).await, refused());
        assert_eq!(tries(Some(9), refused()).await, refused());
    }

    #[test]
    fn a_phrase_of_12_words_and_one_of_24_both_open_each_to_its_own_key() {
        let twelve = "legal winner thank year wave sausage worth useful legal winner thank yellow";
        let twenty_four = "legal winner thank year wave sausage worth useful \
                           legal winner thank year wave sausage worth useful \
                           legal winner thank year wave sausage worth title";
        assert!(is_a_recovery_phrase(twelve));
        assert!(is_a_recovery_phrase(twenty_four));
        let key = |phrase| Signer::public_key(&words_of_phrase(phrase).unwrap().moved);
        let of_the_entropy = mldsa::SigningKey::from_seed(&[0x7f; 32]);
        assert_eq!(key(twenty_four), Signer::public_key(&of_the_entropy));
        assert_ne!(key(twelve), key(twenty_four));
    }

    #[test]
    fn what_an_accounts_devices_sealed_to_a_phrase_opens_by_typing_it_on_its_network_alone() {
        let phrase = new_recovery_phrase();
        let words = words_of_phrase(&phrase).unwrap().opens;
        let archive = Opened {
            generation: 1,
            epoch: 4,
            key: [9; 32],
        };
        let random = [3; mls_keys::recovery::RANDOM];
        let sealed = mls_keys::recovery::seal(
            &words.sealing_key(),
            b"duckpond",
            7,
            "chat",
            &archive,
            random,
        );
        let seals = [identity_contract::RecoverySeal {
            program: "chat".into(),
            generation: 1,
            epoch: 4,
            sealed: sealed.unwrap(),
        }];
        let typed = words_of_phrase(&phrase).unwrap().opens;
        let opened = BTreeMap::from([("chat".to_owned(), vec![archive])]);
        assert_eq!(typed.open("duckpond-725bcad1", 7, &seals), opened);
        assert!(typed.open("elsewhere-725bcad1", 7, &seals).is_empty());
        let others = words_of_phrase(&new_recovery_phrase()).unwrap().opens;
        assert!(others.open("duckpond-725bcad1", 7, &seals).is_empty());
    }

    #[test]
    fn what_the_words_opened_is_kept_before_a_join_goes_on_and_a_store_that_refuses_ends_it() {
        use crate::contract::testing::{refuse_secrets, secrets_kept};
        use futures::executor::block_on;
        let archive = Opened {
            generation: 1,
            epoch: 4,
            key: [9; 32],
        };
        let secret = [4; 32];
        let left = mls_role::ForWords {
            secret,
            computers: vec![vec![1; 32]],
        };
        let unsealed = Unsealed {
            archives: BTreeMap::from([("chat".to_owned(), vec![archive])]),
            account_key: account_key::Left::of("mls".into(), vec![(3, left)]),
        };
        let named = |chain, program, key| {
            let signer = "aa01";
            let owner = Owner {
                chain,
                signer,
                program,
            };
            owner.named(key)
        };
        let (keeps, refuses) = ("words-keep-725bcad1", "words-refuse-725bcad1");
        let in_chat = named(keeps, "chat", SECRET);
        let in_mls = named(keeps, "mls", mls_role::BY_WORDS);
        let kept = unsealed.kept(keeps, "aa01");
        assert_eq!(block_on(keep(&kept)), Ok(()));
        assert_eq!(
            secrets_kept().get(&in_chat),
            Some(&abi::encode(&vec![archive]))
        );
        let by_words = mls_role::ByWords { version: 3, secret };
        assert_eq!(
            secrets_kept().get(&in_mls),
            Some(&abi::encode(&vec![by_words])),
            "as the program's view reads it"
        );
        block_on(forget(&kept));
        for name in [&in_chat, &in_mls] {
            assert_eq!(secrets_kept().get(name), None);
        }
        let full = Phrase::as_is("This browser has no room left.");
        refuse_secrets(
            &named(refuses, "mls", mls_role::BY_WORDS),
            KeyRefusal::Denied(full.clone()),
        );
        assert_eq!(block_on(keep(&unsealed.kept(refuses, "aa01"))), Err(full));
    }

    #[test]
    fn words_are_typed_again_only_for_what_they_do_not_do_yet() {
        let key = |scheme, byte: u8, label: Option<&str>| Key {
            scheme,
            key: vec![byte; 32],
            label: label.map(Into::into),
            added_at: 0,
        };
        let device = key(abi::Scheme::MlDsa65, 1, Some("Laptop"));
        let old_device = key(abi::Scheme::Ed25519, 2, Some("Phone"));
        let classical = key(abi::Scheme::Ed25519, 3, Some(LABEL));
        let moved = key(abi::Scheme::MlDsa65, 4, Some(LABEL));
        let opens = |byte: u8| RecoveryKey {
            key: vec![byte; 32],
            scheme: SCHEME.into(),
            sealing_key: vec![0; 4],
            published_at: 0,
        };
        let before = |words: &Key, moved_device| {
            left_to_do(&[device.clone(), words.clone()], None, moved_device)
        };
        assert_eq!(before(&classical, true), Some(Retype::Move));
        assert_eq!(before(&classical, false), None, "a device not moved yet");
        assert_eq!(before(&moved, true), None);
        let now = |words: &Key, known: &[RecoveryKey]| {
            left_to_do(&[device.clone(), words.clone()], Some(known), true)
        };
        assert_eq!(now(&moved, &[]), Some(Retype::OpenMessages));
        assert_eq!(now(&classical, &[]), Some(Retype::OpenMessages));
        assert_eq!(now(&moved, &[opens(4)]), None);
        assert_eq!(now(&old_device, &[]), None, "no words are on the account");
        let papers = [
            device.clone(),
            moved.clone(),
            key(abi::Scheme::MlDsa65, 5, Some(LABEL)),
        ];
        let one_typed = left_to_do(&papers, Some(&[opens(4)]), true);
        assert_eq!(
            one_typed,
            Some(Retype::OpenMessages),
            "a second paper is still asked for"
        );
    }

    #[test]
    fn words_that_open_messages_never_do_it_by_the_key_a_move_removes() {
        let on = |moved: bool, classical: bool| Seated {
            moved: moved.then_some(7),
            classical: classical.then_some(7),
        };
        let does = |adds, removes_classical| Steps {
            adds,
            removes_classical,
        };
        let (post_quantum, classical) = (abi::Scheme::MlDsa65, abi::Scheme::Ed25519);
        for device_moved in [false, true] {
            let steps = |seated| steps(&seated, 7, true, device_moved);
            assert_eq!(steps(on(false, false)), does(Some(post_quantum), false));
            assert_eq!(steps(on(false, true)), does(Some(post_quantum), true));
            assert_eq!(steps(on(true, true)), does(None, true));
            assert_eq!(steps(on(true, false)), does(None, false));
        }
        let older = |seated, device_moved| steps(&seated, 7, false, device_moved);
        assert_eq!(older(on(false, false), false), does(Some(classical), false));
        assert_eq!(older(on(false, true), false), does(None, false));
        assert_eq!(
            older(on(false, false), true),
            does(Some(post_quantum), false)
        );
        assert_eq!(older(on(false, true), true), does(Some(post_quantum), true));
    }

    #[test]
    fn a_join_lets_go_of_the_opened_keys_only_once_it_is_known_not_to_have_landed() {
        let on_an_account = "that key is on an account";
        let refused = abi::Refusal::new(abi::reason::ALREADY_EXISTS, on_an_account);
        let refused = Unlanded::Refused(refused);
        let unsent = Unlanded::Unsent(Phrase::as_is("the key is locked"));
        let unknown = Unlanded::Unknown(Phrase::as_is("the node stopped answering"));
        for unlanded in [&refused, &unsent, &unknown] {
            assert_eq!(ended(unlanded, &Ok(Some(7)), 7), Ended::Joined);
            assert_eq!(
                ended(unlanded, &Err(Phrase::as_is("away")), 7),
                Ended::Unknown
            );
        }
        for unlanded in [&refused, &unsent] {
            assert_eq!(ended(unlanded, &Ok(None), 7), Ended::Refused);
            assert_eq!(ended(unlanded, &Ok(Some(8)), 7), Ended::Refused);
        }
        assert_eq!(ended(&unknown, &Ok(None), 7), Ended::Unknown);
    }
}
