//! Whether a signed write landed: the step a writer takes on each head it hears ([`on_head`], [`looked`],
//! [`after_send`]) until a block carries its frame or the node refuses it; [`Landing`] takes it, and [`land`] drives it.

use crate::wire::{Frame, Located, Receipt, Tip, TxAsk, TxRef, salt};
use crate::{Client, Error, Result, SignError, Signer};
use abi::Refusal;

/// Where a write stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holding {
    /// Not signed: no head was heard to anchor it on.
    Unsigned,
    /// Signed, a block may carry it up to `until`, and sent last on the head at `sent`.
    Signed { until: u64, sent: u64 },
}

/// What the writer does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// Sign it anew, anchored on the head heard.
    Sign,
    /// Look its frame up by id.
    Look,
    /// Send the frame it holds again.
    Send,
    /// Nothing until the next head.
    Wait,
    /// A block carried it: the transaction as the node keeps it.
    Carried(Box<Located>),
    /// The node refused the frame before any pool took it.
    Refused(Refusal),
}

pub fn on_head(holding: Holding, height: u64) -> Next {
    match holding {
        Holding::Unsigned => Next::Sign,
        Holding::Signed { sent, .. } => match height > sent {
            true => Next::Look,
            false => Next::Wait,
        },
    }
}

pub fn looked(holding: Holding, height: u64, found: Result<Option<Located>>) -> Next {
    match (found, holding) {
        (Ok(Some(located)), _) => Next::Carried(Box::new(located)),
        (Err(_), _) => Next::Wait,
        (Ok(None), Holding::Unsigned) => Next::Sign,
        (Ok(None), Holding::Signed { until, .. }) => match height <= until {
            true => Next::Send,
            false => Next::Sign,
        },
    }
}

pub fn after_send(sent: &Result<Receipt>) -> Next {
    match sent {
        Err(Error::Refused(refusal)) => match refusal.reason.as_str() {
            abi::reason::ANCHOR | abi::reason::DUPLICATE => Next::Wait,
            _ => Next::Refused(refusal.clone()),
        },
        Ok(_) | Err(_) => Next::Wait,
    }
}

/// How a write ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Landed {
    /// A block carried its frame.
    Carried { frame: Frame, located: Box<Located> },
    /// The node refused its frame outright.
    Refused { frame: Frame, refusal: Refusal },
    /// Its signer did not sign it.
    Unsigned(SignError),
}

/// One write to one network, held until it lands: its op, and the frame it was last signed as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    network: Vec<u8>,
    target: String,
    payload: Vec<u8>,
    frame: Option<Frame>,
    sent: u64,
}

impl Landing {
    pub fn new(network: &[u8], target: &str, payload: Vec<u8>) -> Self {
        Self {
            network: network.to_vec(),
            target: target.to_owned(),
            payload,
            frame: None,
            sent: 0,
        }
    }

    pub fn holding(&self) -> Holding {
        match &self.frame {
            None => Holding::Unsigned,
            Some(frame) => Holding::Signed {
                until: frame.body.until(),
                sent: self.sent,
            },
        }
    }

    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    pub async fn on_head(
        &mut self,
        client: &Client,
        signer: &dyn Signer,
        tip: Tip,
    ) -> Option<Landed> {
        let mut next = on_head(self.holding(), tip.height);
        loop {
            next = match next {
                Next::Look => {
                    let found = match &self.frame {
                        Some(frame) => client.tx(&lookup(frame)).await,
                        None => Ok(None),
                    };
                    looked(self.holding(), tip.height, found)
                }
                Next::Sign => {
                    let payload = self.payload.clone();
                    let signed = Frame::sign(
                        signer,
                        &self.network,
                        tip,
                        Some(salt()),
                        &self.target,
                        payload,
                    )
                    .await;
                    match signed {
                        Ok(frame) => {
                            self.frame = Some(frame);
                            Next::Send
                        }
                        Err(refused) => return Some(Landed::Unsigned(refused)),
                    }
                }
                Next::Send => {
                    let frame = self.frame.as_ref()?;
                    self.sent = tip.height;
                    after_send(&client.preconfirm(frame.encode()).await)
                }
                Next::Wait => return None,
                Next::Carried(located) => {
                    let frame = self.frame.clone()?;
                    return Some(Landed::Carried { frame, located });
                }
                Next::Refused(refusal) => {
                    let frame = self.frame.clone()?;
                    return Some(Landed::Refused { frame, refusal });
                }
            };
        }
    }
}

fn lookup(frame: &Frame) -> TxAsk {
    TxAsk {
        tx: TxRef::Hash(frame.body.id()),
        most: 0,
    }
}

pub async fn land(client: &Client, signer: &dyn Signer, mut landing: Landing) -> Result<Landed> {
    use futures::StreamExt as _;
    let mut block_time = client.block_time();
    loop {
        match client.heads_kept().await {
            Ok(mut heads) => {
                while let Some(Ok(head)) = heads.next().await {
                    let tip = Tip {
                        height: head.height,
                        id: head.id,
                    };
                    if let Some(landed) = landing.on_head(client, signer, tip).await {
                        return Ok(landed);
                    }
                }
            }
            Err(error) if error.refused_by_the_node() => return Err(error),
            Err(_) => {}
        }
        block_time = Some(client.answering(block_time).await?);
    }
}

#[cfg(test)]
mod tests;
