//! A wake's notice worded from its own network, read with the record's reader key: the notice by its
//! number, the place it is filed in and who said its message, worded by `notice-words`.

use borsh::{BorshDeserialize, BorshSerialize};
use conversations::{Address, MsgRow, Resource};
use noded_client::wire::Layer;
use noded_client::{Asked, Client, SignError, Signer};
use notifications_contract::{Change, Kind};
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde::Serialize;

use crate::Record;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub title: String,
    pub body: String,
    pub link: Option<String>,
    pub tag: Option<String>,
    pub thread: Option<String>,
}

struct Reader(Ed25519KeyPair);

impl Signer for Reader {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        self.0.public_key().as_ref().to_vec()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        let signed = self
            .0
            .sign(&commonware_utils::union_unique(namespace, message));
        Box::pin(std::future::ready(Ok(signed.as_ref().to_vec())))
    }
}

struct Network<'a> {
    client: Client,
    reader: Reader,
    record: &'a Record,
}

impl Network<'_> {
    async fn ask<R: BorshDeserialize, Q: BorshSerialize>(
        &self,
        target: &str,
        query: &Q,
    ) -> Result<R, String> {
        let network = self.record.network.as_bytes();
        let answer = self
            .client
            .query(
                Layer::Preconfirmed,
                &self.reader,
                network,
                target,
                abi::encode(query),
            )
            .await
            .map_err(|asked| match asked {
                Asked::Unsigned(refused) => refused.0,
                Asked::Node(error) => error.to_string(),
            })?;
        abi::decode(&answer)
            .map_err(|_| format!("{target} answered what this reader does not read"))
    }

    async fn place_of(
        &self,
        source: &Resource,
        message: bool,
    ) -> Result<Option<(Address, Option<u64>)>, String> {
        if message {
            let asked = conversations::Query::Label {
                resource: source.clone(),
            };
            let conversations::Reply::Label(Some(label)) = self
                .ask::<conversations::Reply, _>(conversations::PROGRAM, &asked)
                .await?
            else {
                return Ok(None);
            };
            let path: Vec<&str> = label.path.iter().map(String::as_str).collect();
            return Ok(conversations::link::of(&path));
        }
        let asked = conversations::Query::PlaceOf {
            object: source.clone(),
        };
        let conversations::Reply::Place(place) = self
            .ask::<conversations::Reply, _>(conversations::PROGRAM, &asked)
            .await?
        else {
            return Ok(None);
        };
        let place = place.unwrap_or_else(|| Address::at(source.clone(), Vec::new()));
        Ok(Some((place, None)))
    }

    async fn said(&self, at: &str, message_id: &str) -> Result<Option<notice_words::Said>, String> {
        let asked = conversations::Query::MessageById {
            message_id: message_id.to_owned(),
        };
        let conversations::Reply::Message(Some(row)) = self
            .ask::<conversations::Reply, _>(conversations::PROGRAM, &asked)
            .await?
        else {
            return Ok(None);
        };
        let Some(number) = row.author.account() else {
            return Ok(None);
        };
        let asked = identity::Query::Profile { number };
        let identity::Reply::Profile(Some(profile)) =
            self.ask::<identity::Reply, _>(at, &asked).await?
        else {
            return Ok(None);
        };
        Ok(Some(said_by(&row, &profile)))
    }
}

fn said_by(row: &MsgRow, profile: &identity::Profile) -> notice_words::Said {
    let text = row
        .notice()
        .map_or_else(|| row.text.clone(), |notice| notice.detail.clone());
    let by = match profile.kind {
        identity::Kind::System(_) => None,
        _ => Some(profile.name.clone()),
    };
    notice_words::Said { by, text }
}

fn shows(kind: &Kind) -> bool {
    !matches!(kind, Kind::Withdrawn | Kind::TransferredOut { .. })
}

fn source_of(change: &Change) -> Resource {
    Resource {
        program: change.source.program.to_string(),
        kind: change.source.object.kind().to_owned(),
        id: change.source.object.id().to_owned(),
    }
}

fn is_a_message(source: &Resource) -> bool {
    source.program == conversations::PROGRAM && source.kind == conversations::attributed::MESSAGE
}

fn link(network: &str, place: &Address, seq: Option<u64>) -> String {
    let path = conversations::link::path(place, seq).join("/");
    format!("duck://{network}/@{}/{path}", conversations::PROGRAM)
}

pub async fn compose(record: &Record, change: u64) -> Result<Option<Shown>, String> {
    let reader = Ed25519KeyPair::from_seed_unchecked(&record.reader)
        .map_err(|_| "a reader key's seed is not an Ed25519 seed".to_owned())?;
    let client = Client::new(record.url.clone());
    let notifications = client
        .bound(notifications_contract::ROLE)
        .await
        .map_err(|error| error.to_string())?;
    let identity = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| error.to_string())?;
    let network = Network {
        client,
        reader: Reader(reader),
        record,
    };
    let asked = notifications_contract::Query::Notice { seq: change };
    let notifications_contract::Reply::Notice(Some(notice)) = network
        .ask::<notifications_contract::Reply, _>(&notifications, &asked)
        .await?
    else {
        return Ok(None);
    };
    let change = notice.change;
    if !shows(&change.kind) {
        return Ok(None);
    }
    let source = source_of(&change);
    let message = is_a_message(&source);
    let Some((place, seq)) = network.place_of(&source, message).await? else {
        return Ok(None);
    };
    let asked = conversations::Query::Label {
        resource: place.resource.clone(),
    };
    let conversations::Reply::Label(Some(label)) = network
        .ask::<conversations::Reply, _>(conversations::PROGRAM, &asked)
        .await?
    else {
        return Ok(None);
    };
    let said = match message {
        true => network.said(&identity, &source.id).await?,
        false => None,
    };
    Ok(Some(Shown {
        title: label.title,
        body: notice_words::body(&change.reason, said.as_ref()),
        link: Some(link(&record.network, &place, seq)),
        tag: Some(format!("{}/{}", record.chain, change.seq)),
        thread: Some(conversations::link::path(&place, None).join("/")),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_links_under_conversations_with_its_seq() {
        let place = Address::at(
            Resource::new("ducktape-industries/chat", "room", "general"),
            Vec::new(),
        );
        assert_eq!(
            link("duckpond-725bcad1", &place, Some(7)),
            "duck://duckpond-725bcad1/@ducktape-industries/conversations/@ducktape-industries/chat/room/general/7"
        );
    }

    #[test]
    fn a_takedown_is_never_worded() {
        assert!(shows(&Kind::Added));
        assert!(!shows(&Kind::Withdrawn));
        assert!(!shows(&Kind::TransferredOut { to: 3 }));
    }
}
