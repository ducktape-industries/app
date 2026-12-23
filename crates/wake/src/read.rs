//! What the device asks a network of one notice, with the reader key it keeps for it: the finished
//! notice by its number, and when a ring is over.
use ducktape_locale::{Both, Phrase};
use ed25519_dalek::{Signer as _, SigningKey};
use futures::StreamExt as _;
use noded_client::wire::Layer;
use noded_client::{Asked, Client, SignError, Signer};
use notifications_contract::{Query, ROLE, Reply, Told, tables::ENDS};

use crate::Network;
use crate::said::linked;

struct Reader(SigningKey);

/// The key a network reads `seed`'s signature by.
pub fn reader_key(seed: &[u8; 32]) -> Vec<u8> {
    Reader(SigningKey::from_bytes(seed)).public_key()
}

impl Signer for Reader {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        self.0.verifying_key().to_bytes().to_vec()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        let signed = self
            .0
            .sign(&commonware_utils::union_unique(namespace, message));
        Box::pin(std::future::ready(Ok(signed.to_bytes().to_vec())))
    }
}

pub(crate) const UNREAD: Both<&str> = Both::new(
    "the network answered a notice in a shape this app does not read",
    "네트워크가 이 앱이 읽지 못하는 형태로 알림에 답했습니다",
);
const BEHIND: Both<&str> = Both::new(
    "the network's node has not come to this notice yet",
    "네트워크의 노드가 아직 이 알림까지 따라오지 못했습니다",
);
const SILENT: Both<&str> = Both::new(
    "the network says nothing of this ring",
    "네트워크에 이 전화에 대한 정보가 없습니다",
);

async fn ask(client: &Client, network: &Network, query: Query) -> Result<Reply, Phrase> {
    let reader = Reader(SigningKey::from_bytes(&network.reader));
    let answer = client
        .role_query(
            Layer::Preconfirmed,
            &reader,
            network.network.as_bytes(),
            ROLE,
            abi::encode(&query),
        )
        .await
        .map_err(Asked::said)?;
    abi::decode(&answer).map_err(|_| UNREAD.into())
}

async fn told(client: &Client, network: &Network, change: u64) -> Result<Option<Told>, Phrase> {
    match ask(client, network, Query::Told { seq: change }).await? {
        Reply::Told(None) => Ok(None),
        Reply::Told(Some(told)) => told.read().map(Some).ok_or_else(|| UNREAD.into()),
        _ => Err(UNREAD.into()),
    }
}

/// What the network says of `change`: none only once its node has come to that change and has
/// nothing of it. A node behind the one that sent the push answers none too, and that says nothing.
async fn asked(client: &Client, network: &Network, change: u64) -> Result<Option<Told>, Phrase> {
    let notice = told(client, network, change).await?;
    if notice.is_some() {
        return Ok(notice);
    }
    match ask(client, network, Query::Head).await? {
        Reply::Head(head) if head >= change => told(client, network, change).await,
        Reply::Head(_) => Err(BEHIND.into()),
        _ => Err(UNREAD.into()),
    }
}

pub(crate) async fn notice(network: &Network, change: u64) -> Result<Option<Told>, Phrase> {
    asked(&Client::new(network.url.clone()), network, change).await
}

/// What answers a ring, and what leaves it once answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    pub answer: String,
    pub leave: String,
}

pub async fn links(network: &Network, ring: u64) -> Result<Links, Phrase> {
    let words = notice(network, ring).await?.and_then(|told| told.words);
    let words = words.ok_or(SILENT)?;
    let words = words.read().ok_or(UNREAD)?;
    Ok(Links {
        answer: linked(network, words.link.as_deref()),
        leave: linked(network, words.leave.as_deref()),
    })
}

/// Follows ring `ring` until its network says it is over: true then. False once the network cannot be
/// followed, or no longer, for that ends no ring: its end comes as a push.
pub async fn ended(network: &Network, ring: u64) -> bool {
    let client = Client::new(network.url.clone());
    let Ok(program) = client.bound(ROLE).await else {
        return false;
    };
    while let Ok(mut writes) = client.changed_keys(&program).await {
        if over(asked(&client, network, ring).await) {
            return true;
        }
        let mut heard = false;
        while let Some(Ok(block)) = writes.next().await {
            heard = true;
            let ends = block.writes.iter().any(|(key, _)| ENDS.owns(key));
            if ends && over(asked(&client, network, ring).await) {
                return true;
            }
        }
        if !heard {
            break;
        }
    }
    false
}

/// Whether its network said that a ring is over; a network that gave no answer did not.
fn over(answered: Result<Option<Told>, Phrase>) -> bool {
    answered.is_ok_and(|told| !told.is_some_and(|told| told.stands))
}
