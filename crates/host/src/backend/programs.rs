//! A network's programs, asked and sent ops in their own JSON by the interfaces their code publishes
//! (`noded_client::programs`), with the key seated for the network or the one that founded it.

use std::sync::Arc;

use ducktape_locale::Phrase;
use noded_client::Signer;
use noded_client::hex::hex_encode;
use noded_client::landing::{Landed, Landing, land};
use noded_client::programs::{Host, Node, Unanswered};
use noded_client::wire::Layer;
use serde_json::Value;

use super::{NetworkSeat, RpcClient, blobs, views};
use crate::teardown::Reach;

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
            blocks: &self.client,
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
        let section = views::section(&code, borsh_json::SECTION)
            .ok_or_else(|| Unanswered::Unasked(phrase!(program_publishes_no_interface, program)))?;
        borsh_json::Interface::read(section)
            .map_err(|why| Unanswered::Unasked(phrase!(interface_does_not_read, program, why)))
    }
}

fn unfetched(fetch: blobs::Fetch) -> Unanswered {
    match &fetch {
        blobs::Fetch::Unreachable(_) => Unanswered::Unreached(fetch.said()),
        _ => Unanswered::Unasked(fetch.said()),
    }
}

impl Host for Seat {
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Unanswered>> {
        Box::pin(async move {
            let interface = self.interface(program).await?;
            let payload = interface.encode_query(&query).map_err(|fault| {
                Unanswered::Unasked(phrase!(program_answers_no_such_query, program, fault))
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
                Unanswered::Unasked(phrase!(answer_of_program_does_not_read, program, fault))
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
                Unanswered::Unasked(phrase!(program_takes_no_such_op, program, fault))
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
