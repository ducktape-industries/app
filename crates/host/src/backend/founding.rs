//! The app's side of founding: the founder's key this device keeps, and the seat model accounts
//! are read and added through, its programs read by the interfaces their code publishes.

use std::sync::Arc;

use ducktape_founding::{Host, IN_DOUBT, Node};
use ducktape_teardown::Reach;
use noded_client::Signer;
use noded_client::hex::hex_encode;
use noded_client::landing::{Landed, Landing, land};
use noded_client::wire::Layer;
use serde_json::Value;

use super::{NetworkSeat, RpcClient, blobs, views};
use crate::contract::KeyKind;

pub async fn founder_key(network: &str, founded: u64) -> Result<(String, Arc<dyn Signer>), String> {
    let os = crate::contract::os();
    let keyring = noded_client::keyring::founding(os.disk(), &os.dirs().remotes, network, founded)?;
    match os.make_device_key(&keyring, KeyKind::Ed25519).await {
        Ok(Some(key)) => Ok((keyring, key)),
        Ok(None) => Err(
            "This device keeps a password-locked key under that name. Name the network otherwise."
                .to_owned(),
        ),
        Err(refused) => Err(refused.sentence()),
    }
}

pub async fn held_founder_key(
    keyring: Option<String>,
    network: &str,
    founded: u64,
) -> Result<(String, Arc<dyn Signer>), String> {
    let os = crate::contract::os();
    let gone = || {
        format!(
            "This device no longer holds the key it founded {network} with, so this founding can't go on here. Forget it to found again."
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
    pub fn new(client: RpcClient, seat: &NetworkSeat) -> Result<Seat, String> {
        let signer = seat.seated_signer().map_err(|refusal| refusal.message)?;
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

    async fn interface(&self, program: &str) -> Result<borsh_json::Interface, abi::Refusal> {
        let roster = views::programs(&self.client, &self.network, self.signer.as_ref())
            .await
            .map_err(|fetch| unasked(fetch.to_string()))?;
        let listed = roster
            .iter()
            .find(|entry| entry.name == program && !entry.bare)
            .ok_or_else(|| {
                let sentence = format!("the network runs no {program}");
                abi::Refusal::new(abi::reason::UNKNOWN_PROGRAM, sentence)
            })?;
        let (code, _) = blobs::kept_bytes(&self.client, &listed.code)
            .await
            .map_err(|fetch| unasked(fetch.to_string()))?;
        let section = views::section(&code, borsh_json::SECTION)
            .ok_or_else(|| unasked(format!("{program} publishes no interface")))?;
        borsh_json::Interface::read(section)
            .map_err(|why| unasked(format!("{program}'s interface does not read: {why}")))
    }
}

fn unasked(sentence: String) -> abi::Refusal {
    abi::Refusal::new(abi::reason::INVALID_INPUT, sentence)
}

impl Host for Seat {
    fn ask<'a>(
        &'a self,
        program: &'a str,
        query: Value,
    ) -> rt::Fut<'a, Result<Value, abi::Refusal>> {
        Box::pin(async move {
            let interface = self.interface(program).await?;
            let payload = interface
                .encode_query(&query)
                .map_err(|fault| unasked(format!("{program} answers no such query: {fault}")))?;
            let answer = self
                .client
                .query(
                    Layer::Confirmed,
                    self.signer.as_ref(),
                    self.network.as_bytes(),
                    program,
                    payload,
                )
                .await
                .map_err(|asked| match asked {
                    noded_client::Asked::Unsigned(refusal) => unasked(refusal.0),
                    noded_client::Asked::Node(noded_client::Error::Refused(refusal)) => refusal,
                    noded_client::Asked::Node(error) => unasked(error.to_string()),
                })?;
            interface
                .decode_reply(&answer)
                .map_err(|fault| unasked(format!("{program}'s answer does not read: {fault}")))
        })
    }

    fn encode<'a>(
        &'a self,
        program: &'a str,
        op: Value,
    ) -> rt::Fut<'a, Result<Vec<u8>, abi::Refusal>> {
        Box::pin(async move {
            let interface = self.interface(program).await?;
            interface
                .encode_op(&op)
                .map_err(|fault| unasked(format!("{program} takes no such op: {fault}")))
        })
    }

    fn send<'a>(
        &'a self,
        program: &'a str,
        op: Value,
    ) -> rt::Fut<'a, Result<Vec<u8>, abi::Refusal>> {
        Box::pin(async move {
            let payload = self.encode(program, op).await?;
            let landing = Landing::new(self.network.as_bytes(), program, payload);
            let landed = land(&self.client, self.signer.as_ref(), landing)
                .await
                .map_err(|error| unasked(error.to_string()))?;
            let receipt = match landed {
                Landed::Carried { located, .. } => located.tx.receipt,
                Landed::Refused { refusal, .. } => return Err(refusal),
                Landed::Unknown { .. } => {
                    let untold = "The op was sent, and nothing tells whether it ran.";
                    return Err(abi::Refusal::new(IN_DOUBT, untold));
                }
                Landed::Unsigned(unsigned) => return Err(unasked(unsigned.0)),
            };
            match receipt.map(|receipt| receipt.outcome) {
                Some(abi::Outcome::Applied { output }) => Ok(output),
                Some(abi::Outcome::Rejected(refusal)) => Err(refusal),
                None => {
                    let unkept = "A block carried the op, but its node keeps no receipt.";
                    Err(abi::Refusal::new(IN_DOUBT, unkept))
                }
            }
        })
    }
}
