//! The cards of this device's own lock screen, each showing how far along one thing of a network is. The OS's list
//! says which are up, and keeps with each all this device needs of it again (`wake::Card`); what a network keeps of
//! them follows that list as each look settles (`settle`).
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use abi::open::{Later, Open};
use ducktape_host::contract::{CardOf, CardRefused, os};
use ducktape_host::locale::{Both, Phrase, phrase};
use noded_client::hex::hex_encode;
use noded_client::wire::Layer;
use push_contract::cards::Card as Held;
use push_contract::{EnrolledCard, Enrollment, Op, Query, Reads, Reply, Sealed, Token, carried};
use sha2::{Digest as _, Sha256};
use store::PageRequest;
use store::progress::{Progress, ProgressAsk};
use wake::{Card, Doer, Network};

use crate::enroll::{
    Asking, Failed, Route, Rows, Settled, UNKNOWN, Want, fresh, unasked, unread, unsealed,
};
use crate::{Address, Device, Notices, Off};

const NOT_ALLOWED: Both<&str> = Both::new(
    "Live Activities are off for Ducktape in this phone's settings",
    "휴대폰 설정에서 Ducktape의 실시간 현황이 꺼져 있습니다",
);
const UNSAID: Both<&str> = Both::new(
    "its network says nothing of how far along this is",
    "네트워크에 이 일이 어디까지 왔는지에 대한 정보가 없습니다",
);
const OVER: Both<&str> = Both::new("this is over already", "이미 끝난 일입니다");
const FACES: &str = "faces";
const WORDS: u32 = 900;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub at: u32,
    pub words: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Last {
    pub shown: Shown,
    pub stays: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Up {
    pub id: String,
    pub card: Card,
    pub address: Option<Address>,
}

pub trait Cards: Send + Sync {
    fn allowed(&self) -> bool;
    fn up(&self) -> Vec<Up>;
    fn raise(
        &self,
        card: Card,
        shown: Shown,
        most: usize,
        face: Option<PathBuf>,
    ) -> rt::Fut<'static, Result<Up, Phrase>>;
    fn show(&self, id: &str, shown: Shown);
    fn lower(&self, id: &str, last: Option<Last>);
}

static RAISING: Mutex<BTreeSet<CardOf>> = Mutex::new(BTreeSet::new());

fn raising() -> MutexGuard<'static, BTreeSet<CardOf>> {
    RAISING.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Turn<'a>(&'a CardOf);

impl<'a> Turn<'a> {
    fn of(card: &'a CardOf) -> Option<Self> {
        let first = raising().insert(card.clone());
        match first {
            true => Some(Turn(card)),
            false => None,
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        raising().remove(self.0);
    }
}

fn is_of(up: &Up, chain: &str, address: &str) -> bool {
    (up.card.chain.as_str(), up.card.address.as_str()) == (chain, address)
}

pub async fn raise(device: &dyn Device, cards: &dyn Cards, of: &CardOf) -> Result<(), CardRefused> {
    if !cards.allowed() {
        return Err(CardRefused::NotAllowed(NOT_ALLOWED.into()));
    }
    let Some(_turn) = Turn::of(of) else {
        return Ok(());
    };
    let is_up = cards
        .up()
        .iter()
        .any(|up| is_of(up, &of.chain, &of.address));
    if is_up {
        return Ok(());
    }
    let put = put_up(device, cards, of).await;
    put.map_err(|failed| CardRefused::Failed(failed.said()))
}

pub fn lower(cards: &dyn Cards, chain: &str, address: &str) {
    let of = cards
        .up()
        .into_iter()
        .filter(|up| is_of(up, chain, address));
    of.for_each(|up| cards.lower(&up.id, None));
}

pub(crate) fn clear(cards: &dyn Cards, chain: &str) {
    let of = cards.up().into_iter().filter(|up| up.card.chain == chain);
    of.for_each(|up| cards.lower(&up.id, None));
}

async fn put_up(device: &dyn Device, cards: &dyn Cards, of: &CardOf) -> Settled<()> {
    let row = Rows::new(device.items()).of(&of.chain).await?;
    let row = row.ok_or_else(|| Failed::Stopped(UNKNOWN.into()))?;
    let want = Want::of(&row);
    let asking = Asking::at(row.url.clone(), &want).await?;
    let no_push = || Notices::Off(Off::NoPush);
    let way = asking.way().await?;
    let way = way.ok_or_else(|| Failed::Stopped(Phrase::each(|tongue| no_push().says(tongue))))?;
    let [query, reply] = of.asks;
    let asks = ProgressAsk { query, reply };
    let progress = asking.progress(&of.address, &asks).await?;
    let progress = progress.ok_or_else(|| Failed::Stopped(UNSAID.into()))?;
    if progress.over.is_some() {
        return Err(Failed::Stopped(OVER.into()));
    }
    let (who, face) = drawn_by(&row, progress.who).await;
    let seed = hex_encode(&rand::random::<[u8; 32]>());
    let tongue = wake::tongue(&*device.items(), "").await;
    let card = Card::of((&of.chain, &of.address), asks, seed, &progress, who, tongue);
    let shown = shown(&card, &progress)?;
    let most = said(&card, &Open::carried(vec![0; WORDS as usize]))?.len();
    let up = cards.raise(card, shown, most, face).await;
    let up = up.map_err(Failed::Device)?;
    let enrolled = asking.enroll_card(&way, &row, &up, None).await;
    if enrolled.is_err() {
        cards.lower(&up.id, None);
    }
    enrolled
}

async fn drawn_by(row: &Network, who: Option<u64>) -> (Option<Doer>, Option<PathBuf>) {
    let Some(account) = who else {
        return (None, None);
    };
    let folder = os().dirs().cache.join(FACES);
    if let Err(error) = std::fs::create_dir_all(&folder) {
        tracing::warn!(target: "ducktape::push", %error, "no face is kept for a card");
    }
    let Some(face) = wake::face(row, account, &folder).await else {
        return (None, None);
    };
    let picture = (!face.picture.is_empty()).then(|| folder.join(&face.picture));
    let doer = Doer {
        account,
        name: face.name,
        agent: face.agent,
    };
    (Some(doer), picture)
}

fn unkept() -> Failed {
    Failed::Device(phrase(
        "this phone keeps a card this app does not read",
        "이 휴대폰에 이 앱이 읽지 못하는 카드가 있습니다",
    ))
}

fn said(card: &Card, progress: &Open<Progress>) -> Settled<String> {
    let own = delivery::Pending::from_seed(card.seed().ok_or_else(unkept)?).recipient();
    let sealed = delivery::seal(own, &fresh(), &abi::encode(progress));
    let sealed = sealed.map_err(|refused| Failed::Stopped(unsealed(&refused)))?;
    Ok(carried(&sealed))
}

fn shown(card: &Card, progress: &Progress) -> Settled<Shown> {
    let words = Open::of(&progress.clone().within(WORDS as usize, true));
    Ok(Shown {
        at: progress.at,
        words: said(card, &words)?,
    })
}

fn seeds(seed: &[u8; 32], plain: &[u8]) -> delivery::Seeds {
    let drawn = |part: u8| -> [u8; 32] {
        let of = Sha256::new()
            .chain_update([part])
            .chain_update(seed)
            .chain_update(plain);
        of.finalize().into()
    };
    let half = |part: u8| -> [u8; 16] {
        let mut half = [0; 16];
        half.copy_from_slice(&drawn(part)[..16]);
        half
    };
    delivery::Seeds {
        ephemeral: drawn(0),
        file_key: half(1),
        nonce: half(2),
    }
}

impl Asking<'_> {
    async fn progress(&self, address: &str, asks: &ProgressAsk) -> Settled<Option<Progress>> {
        let (program, path) =
            ducklink::parts(address).ok_or_else(|| Failed::Stopped(UNSAID.into()))?;
        let network = self.network().as_bytes();
        let asked = asks.asked(path);
        let answer = self
            .client
            .query(Layer::Preconfirmed, &*self.reader, network, &program, asked)
            .await
            .map_err(unasked)?;
        asks.read(&answer).ok_or_else(unread)
    }

    async fn cards(&self) -> Settled<Vec<Held>> {
        let mut held = Vec::new();
        let mut page = PageRequest::default();
        loop {
            let asked = Query::Cards {
                account: self.want.account,
                key: self.key.clone(),
                page: page.clone(),
            };
            let Reply::Cards(cards) = self.ask(asked).await? else {
                return Err(unread());
            };
            for card in cards.items {
                held.push(card.read().ok_or_else(unread)?);
            }
            page.after = cards.next;
            if page.after.is_none() {
                return Ok(held);
            }
        }
    }

    async fn enroll_card(
        &self,
        (program, route): &(String, Route),
        row: &Network,
        up: &Up,
        held: Option<&Held>,
    ) -> Settled<()> {
        let Some(address) = &up.address else {
            return Ok(());
        };
        let seed = up.card.seed().ok_or_else(unkept)?;
        let (routed, sending) = route;
        let token = Token {
            network: sending.clone(),
            address: address.clone(),
        };
        let plain = abi::encode(&(&token, &routed.relay.key));
        let sealed = token.seal(&routed.relay.key, &seeds(&seed, &plain));
        let sealed: Result<Sealed<Open<Enrollment>>, delivery::Refused> =
            sealed.and_then(|token| {
                let enrollment = Enrollment::Card(EnrolledCard {
                    holder: self.holder(row),
                    address: up.card.address.clone(),
                    sender: routed.key,
                    words: Reads::new(delivery::Pending::from_seed(seed).recipient()),
                    token,
                    room: WORDS,
                    draws: Later(true),
                });
                let plain = abi::encode(&(program, Open::of(&enrollment)));
                enrollment.seal(program, &seeds(&seed, &plain))
            });
        let sealed = sealed.map_err(|refused| Failed::Stopped(unsealed(&refused)))?;
        let stands = held.is_some_and(|held| {
            let same = held.registration.sealed == sealed.bytes;
            same && held.stands
        });
        if stands {
            return Ok(());
        }
        let op = Op::RaiseCard {
            address: up.card.address.clone(),
            asks: up.card.asks(),
            sender: routed.key,
            sealed,
        };
        self.submit(program, abi::encode(&op)).await
    }

    async fn redrawn(&self, cards: &dyn Cards, up: &Up) -> bool {
        let read = self.progress(&up.card.address, &up.card.asks()).await;
        let now = read.and_then(|progress| {
            let shown = progress.as_ref().map(|now| shown(&up.card, now));
            Ok((progress, shown.transpose()?))
        });
        match now {
            Ok((Some(progress), Some(shown))) => match progress.over {
                None => {
                    cards.show(&up.id, shown);
                    true
                }
                Some(over) => {
                    let stays = over.stays / 1000;
                    cards.lower(&up.id, (stays > 0).then_some(Last { shown, stays }));
                    false
                }
            },
            Ok(_) => {
                cards.lower(&up.id, None);
                false
            }
            Err(error) => {
                tracing::info!(target: "ducktape::push", chain = up.card.chain, ?error,
                    "a card stands as it was last drawn");
                true
            }
        }
    }
}

pub(crate) async fn settle(
    cards: &dyn Cards,
    asking: &Asking<'_>,
    row: &Network,
    way: Option<&(String, Route)>,
) -> Settled<()> {
    let Some(way) = way else {
        clear(cards, &row.chain);
        return Ok(());
    };
    let of_here = |up: &Up| up.card.chain == row.chain;
    let mut downed = BTreeSet::new();
    for up in cards.up().iter().filter(|up| of_here(up)) {
        if !asking.redrawn(cards, up).await {
            downed.insert(up.id.clone());
        }
    }
    let held = asking.cards().await?;
    let up = cards.up().into_iter();
    let up: Vec<Up> = up
        .filter(of_here)
        .filter(|up| !downed.contains(&up.id))
        .collect();
    let is_down = |held: &&Held| !up.iter().any(|up| up.card.address == held.address);
    for gone in held.iter().filter(is_down) {
        let address = gone.address.clone();
        let op = abi::encode(&Op::LowerCard { address });
        its_own(asking.submit(&way.0, op).await)?;
    }
    for up in &up {
        let held = held.iter().find(|held| held.address == up.card.address);
        if !its_own(asking.enroll_card(way, row, up, held).await)? {
            cards.lower(&up.id, None);
        }
    }
    Ok(())
}

fn its_own(card: Settled<()>) -> Settled<bool> {
    match card {
        Ok(()) => Ok(true),
        Err(Failed::Stopped(why)) => {
            tracing::info!(target: "ducktape::push", ?why, "a network refused a card");
            Ok(false)
        }
        Err(failed) => Err(failed),
    }
}
