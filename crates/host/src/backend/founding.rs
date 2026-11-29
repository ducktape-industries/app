//! The app's side of founding: the founder's key this device keeps, and the seat each founding
//! step acts through, its programs read by the interfaces their code publishes.

use std::sync::Arc;

use ducktape_founding::{Host, Node};
use noded_client::Signer;
use noded_client::wire::Layer;
use serde_json::Value;

use super::{RpcClient, Seated, seated_signer, views};

pub async fn founder_key(network: &str, founded: u64) -> Result<Arc<dyn Signer>, String> {
    let os = crate::contract::os();
    let keyring = noded_client::keyring::bind(os.disk(), &os.dirs().remotes, network, founded)?;
    match os.device_key(&keyring.dir).await {
        Ok(Some(key)) => Ok(key),
        Ok(None) => Err(
            "This device keeps a password-locked key under that name. Name the network otherwise."
                .to_owned(),
        ),
        Err(refused) => Err(refused.sentence()),
    }
}

/// The network a founding step acts on, through the key seated for it.
pub struct Seat {
    client: RpcClient,
    network: String,
    signer: Seated,
}

impl Seat {
    pub fn new(client: RpcClient, network: String) -> Result<Seat, String> {
        let signer = seated_signer(&network).map_err(|refusal| refusal.message)?;
        Ok(Seat {
            client,
            network,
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
        let (code, _) = views::program_bytes(&self.client, &listed.code)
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

    fn hold<'a>(&'a self, codes: Vec<blob::contract::Entry>) -> rt::Fut<'a, Result<(), String>> {
        Box::pin(crate::runtime::hold_codes(
            self.client.clone(),
            self.network.clone(),
            codes,
        ))
    }

    fn put<'a>(
        &'a self,
        blobs: Vec<(String, Vec<u8>)>,
    ) -> rt::Fut<'a, Result<Vec<[u8; 32]>, String>> {
        Box::pin(crate::runtime::put_bytes(
            self.client.clone(),
            self.network.clone(),
            blobs,
        ))
    }
}
