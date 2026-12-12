//! The app's side of founding: the founder's key this device keeps, and the seat model accounts
//! are read and added through, its programs read by the interfaces their code publishes.

use std::sync::Arc;

use ducktape_founding::{Host, Node};
use noded_client::Signer;
use noded_client::wire::Layer;
use serde_json::Value;

use super::{NetworkSeat, RpcClient, Seated, blobs, views};
use crate::contract::KeyKind;

pub async fn founder_key(network: &str, founded: u64) -> Result<(String, Arc<dyn Signer>), String> {
    let os = crate::contract::os();
    let keyring = noded_client::keyring::bind(os.disk(), &os.dirs().remotes, network, founded)?;
    match os
        .make_device_key(&keyring.dir, network, KeyKind::Ed25519)
        .await
    {
        Ok(Some(key)) => Ok((keyring.dir, key)),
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
        None => noded_client::keyring::bound(os.disk(), &os.dirs().remotes, network, founded)?
            .ok_or_else(gone)?,
    };
    match os
        .network_keys(&keyring, network)
        .await
        .map(|keys| keys.classical)
    {
        Ok(Some(key)) => Ok((keyring, key)),
        Ok(None) => Err(gone()),
        Err(refused) => Err(refused.sentence()),
    }
}

/// A network the app acts on, through the key seated for it.
pub struct Seat {
    client: RpcClient,
    network: String,
    signer: Seated,
}

impl Seat {
    pub fn new(client: RpcClient, seat: &NetworkSeat) -> Result<Seat, String> {
        let signer = seat.seated_signer().map_err(|refusal| refusal.message)?;
        Ok(Seat {
            client,
            network: seat.network().to_owned(),
            signer,
        })
    }

    pub fn node(&self) -> Node<'_> {
        Node {
            client: &self.client,
            network: &self.network,
            signer: &self.signer,
            host: self,
        }
    }

    async fn interface(&self, program: &str) -> Result<borsh_json::Interface, abi::Refusal> {
        let roster = views::programs(&self.client, &self.network, &self.signer)
            .await
            .map_err(|fetch| unasked(fetch.to_string()))?;
        let listed = roster
            .iter()
            .find(|entry| entry.name == program && !entry.bare)
            .ok_or_else(|| unasked(format!("the network runs no {program}")))?;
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
                    Layer::Preconfirmed,
                    &self.signer,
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
            ducktape_founding::submit(&self.node(), program, payload).await
        })
    }
}
