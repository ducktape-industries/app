//! The app's side of founding: the founder's key this device keeps, and the seat model accounts
//! are read and added through, its programs read by the interfaces their code publishes.

use std::sync::Arc;

use ducktape_founding::{Host, Node, Unanswered};
use ducktape_locale::{Phrase, phrase};
use ducktape_teardown::Reach;
use noded_client::Signer;
use noded_client::hex::hex_encode;
use noded_client::landing::{Landed, Landing, land};
use noded_client::wire::Layer;
use serde_json::Value;

use super::{NetworkSeat, RpcClient, blobs, views};
use crate::contract::KeyKind;

pub async fn founder_key(network: &str, founded: u64) -> Result<(String, Arc<dyn Signer>), Phrase> {
    let os = crate::contract::os();
    let keyring = noded_client::keyring::founding(os.disk(), &os.dirs().remotes, network, founded)?;
    match os.make_device_key(&keyring, KeyKind::Ed25519).await {
        Ok(Some(key)) => Ok((keyring, key)),
        Ok(None) => Err(phrase(
            "This device keeps a password-locked key under that name. Name the network otherwise.",
            "이 기기에 같은 이름으로 암호가 걸린 키가 있습니다. 네트워크에 다른 이름을 지으세요.",
        )),
        Err(refused) => Err(refused.sentence()),
    }
}

pub async fn held_founder_key(
    keyring: Option<String>,
    network: &str,
    founded: u64,
) -> Result<(String, Arc<dyn Signer>), Phrase> {
    let os = crate::contract::os();
    let gone = || {
        phrase(
            format!(
                "This device no longer holds the key it founded {network} with, so this founding can't go on here. Forget it to found again."
            ),
            format!(
                "{network}을(를) 만들 때 쓴 키가 이 기기에 더는 없어 여기서 이어서 만들 수 없습니다. 다시 만들려면 이 기록을 지우세요."
            ),
        )
    };
    let keyring = match keyring {
        Some(keyring) => keyring,
        None => {
            noded_client::keyring::bound(os.disk(), &os.dirs().remotes, network, founded, None)?
                .ok_or_else(gone)?
        }
    };
    match os.network_keys(&keyring).await.map(|keys| keys.classical) {
        Ok(Some(key)) => Ok((keyring, key)),
        Ok(None) => Err(gone()),
        Err(refused) => Err(refused.sentence()),
    }
}

/// A network the app acts on, through the key seated for it or the one that founded it.
pub struct Seat {
    client: RpcClient,
    network: String,
    signer: Arc<dyn Signer>,
    keys: Vec<String>,
}

impl Seat {
    pub fn new(client: RpcClient, seat: &NetworkSeat) -> Result<Seat, Phrase> {
        let signer = seat.seated_signer().map_err(|refusal| refusal.0)?;
        let mut seated = Seat::founder(client, seat.network(), Arc::new(signer));
        seated.keys.extend(seat.device_keys());
        Ok(seated)
    }

    pub fn founder(client: RpcClient, network: &str, signer: Arc<dyn Signer>) -> Seat {
        Seat {
            client,
            network: network.to_owned(),
            keys: vec![hex_encode(&signer.public_key())],
            signer,
        }
    }

    /// Every key this device keeps for the network, in hex.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    pub fn reach(&self) -> Reach<'_> {
        Reach {
            node: self.node(),
            epochs: &self.client,
        }
    }

    pub fn node(&self) -> Node<'_> {
        Node {
            client: &self.client,
            network: &self.network,
            signer: self.signer.as_ref(),
            host: self,
        }
    }

    async fn interface(&self, program: &str) -> Result<borsh_json::Interface, Unanswered> {
        let roster = views::programs(&self.client, &self.network, self.signer.as_ref())
            .await
            .map_err(unfetched)?;
        let listed = roster
            .iter()
            .find(|entry| entry.name == program && !entry.bare)
            .ok_or_else(|| Unanswered::Absent(program.to_owned()))?;
        let (code, _) = blobs::kept_bytes(&self.client, &listed.code)
            .await
            .map_err(unfetched)?;
        let section = views::section(&code, borsh_json::SECTION).ok_or_else(|| {
            unasked(
                format!("{program} publishes no interface."),
                format!("{program}이(가) 인터페이스를 공개하지 않습니다."),
            )
        })?;
        borsh_json::Interface::read(section).map_err(|why| {
            unasked(
                format!("{program}'s interface does not read: {why}"),
                format!("{program}의 인터페이스를 읽지 못했습니다: {why}"),
            )
        })
    }
}

fn unfetched(fetch: blobs::Fetch) -> Unanswered {
    match &fetch {
        blobs::Fetch::Unreachable(_) => Unanswered::Unreached(fetch.said()),
        _ => Unanswered::Unasked(fetch.said()),
    }
}

fn unasked(english: String, korean: String) -> Unanswered {
    Unanswered::Unasked(phrase(english, korean))
}

impl Host for Seat {
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Unanswered>> {
        Box::pin(async move {
            let interface = self.interface(program).await?;
            let payload = interface.encode_query(&query).map_err(|fault| {
                unasked(
                    format!("{program} answers no such query: {fault}"),
                    format!("{program}이(가) 답하지 않는 질문입니다: {fault}"),
                )
            })?;
            let answer = self
                .client
                .query(
                    Layer::Confirmed,
                    self.signer.as_ref(),
                    self.network.as_bytes(),
                    program,
                    payload,
                )
                .await?;
            interface.decode_reply(&answer).map_err(|fault| {
                unasked(
                    format!("{program}'s answer does not read: {fault}"),
                    format!("{program}의 답을 읽지 못했습니다: {fault}"),
                )
            })
        })
    }

    fn encode<'a>(
        &'a self,
        program: &'a str,
        op: Value,
    ) -> rt::Fut<'a, Result<Vec<u8>, Unanswered>> {
        Box::pin(async move {
            let interface = self.interface(program).await?;
            interface.encode_op(&op).map_err(|fault| {
                unasked(
                    format!("{program} takes no such op: {fault}"),
                    format!("{program}이(가) 받지 않는 요청입니다: {fault}"),
                )
            })
        })
    }

    fn send<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Unanswered>> {
        Box::pin(async move {
            let payload = self.encode(program, op).await?;
            let landing = Landing::new(self.network.as_bytes(), program, payload);
            let landed = land(&self.client, self.signer.as_ref(), landing).await?;
            let receipt = match landed {
                Landed::Carried { located, .. } => located.tx.receipt,
                Landed::Refused { refusal, .. } => return Err(Unanswered::Refused(refusal)),
                Landed::Unknown { .. } => return Err(Unanswered::InDoubt),
                Landed::Unsigned(unsigned) => return Err(unsigned.into()),
            };
            match receipt.map(|receipt| receipt.outcome) {
                Some(abi::Outcome::Applied { output }) => Ok(output),
                Some(abi::Outcome::Rejected(refusal)) => Err(Unanswered::Refused(refusal)),
                None => {
                    tracing::warn!(
                        "a block carried an op to {program}, but its node keeps no receipt"
                    );
                    Err(Unanswered::InDoubt)
                }
            }
        })
    }
}
