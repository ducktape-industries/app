//! Whether a signed write landed: the step a writer takes on each head it hears ([`on_head`], [`looked`], [`after_send`]).
//! A write is signed again only when no block carries the frame before it; one whose fate the node cannot tell
//! ends [`Landed::Unknown`]. [`Landing`] takes the steps, and [`land`] drives it.

use crate::wire::{self, Covers, Frame, Located, Receipt, Tip, TxFind, TxFound, salt};
use crate::{Asked, Client, Error, Result, SignError, Signer};
use abi::Refusal;
use borsh::{BorshDeserialize, BorshSerialize};

/// Where a write stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holding {
    /// Not signed: no head was heard to anchor it on.
    Unsigned,
    /// Signed: a block may carry it from `first` through `until`, and `sent` is the head it was last sent on.
    Signed {
        first: u64,
        until: u64,
        sent: u64,
        may_be_held: bool,
    },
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
    /// The node no longer keeps every block that may have carried it.
    Unknown,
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

pub fn looked(holding: Holding, height: u64, found: Result<TxFound>) -> Next {
    let covers = match found {
        Err(_) => return Next::Wait,
        Ok(TxFound {
            located: Some(located),
            ..
        }) => return Next::Carried(Box::new(located)),
        Ok(TxFound { covers, .. }) => covers,
    };
    match holding {
        Holding::Unsigned => Next::Sign,
        Holding::Signed { until, .. } if height <= until => Next::Send,
        Holding::Signed {
            may_be_held: false, ..
        } => Next::Sign,
        Holding::Signed { first, until, .. } => match covers {
            Some(Covers { from, .. }) if from > first => Next::Unknown,
            Some(Covers { through, .. }) if through < until => Next::Wait,
            Some(_) => Next::Sign,
            None => Next::Unknown,
        },
    }
}

pub fn after_send(sent: &Result<Receipt>, an_earlier_send_may_be_held: bool) -> Next {
    match sent {
        Err(Error::Refused(refusal)) => match refusal.reason.as_str() {
            abi::reason::ANCHOR | abi::reason::DUPLICATE => Next::Wait,
            _ if an_earlier_send_may_be_held => Next::Wait,
            _ => Next::Refused(refusal.clone()),
        },
        Ok(_) | Err(_) => Next::Wait,
    }
}

pub fn a_node_may_hold_it_after(sent: &Result<Receipt>) -> bool {
    match sent {
        Err(Error::Refused(refusal)) => refusal.reason == abi::reason::DUPLICATE,
        Err(Error::Unreachable(_) | Error::Offline(_)) => false,
        Ok(_)
        | Err(
            Error::Transport(_) | Error::Decode(_) | Error::Failed { .. } | Error::NotANode { .. },
        ) => true,
        Err(Error::Another(_) | Error::StandIn(_)) => false,
    }
}

/// The node answered that it has the frame.
pub fn a_node_took_it(sent: &Result<Receipt>) -> bool {
    match sent {
        Ok(_) => true,
        Err(Error::Refused(refusal)) => refusal.reason == abi::reason::DUPLICATE,
        Err(_) => false,
    }
}

/// No node wrote this answer: none came, or whatever stands before the node wrote one of its own.
fn came_from_no_node<T>(answer: &Result<T>) -> bool {
    let a_page_of_another =
        |error: &Error| matches!(error, Error::Failed { .. } | Error::NotANode { .. });
    (answer.as_ref()).is_err_and(|error| error.unanswered() || a_page_of_another(error))
}

/// What came back to what a step asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Heard {
    #[default]
    NothingAsked,
    NoNode,
    ANode,
}

/// How a write ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Landed {
    /// A block carried its frame.
    Carried { frame: Frame, located: Box<Located> },
    /// The node refused its frame outright.
    Refused { frame: Frame, refusal: Refusal },
    /// Its frame may be with a node, and nothing here can tell whether a block carried it.
    Unknown { frame: Frame },
    /// Its signer did not sign it.
    Unsigned(SignError),
}

/// One write to one network, held until it lands: its op, and the frame it was last signed as. A writer that may end
/// before it does keeps it [`at rest`](Landing::at_rest).
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Landing {
    network: Vec<u8>,
    target: String,
    payload: Vec<u8>,
    frame: Option<Frame>,
    sent: u64,
    may_be_held: bool,
    #[borsh(skip)]
    taken: bool,
    #[borsh(skip)]
    heard: Heard,
}

impl Landing {
    pub fn new(network: &[u8], target: &str, payload: Vec<u8>) -> Self {
        Self {
            network: network.to_vec(),
            target: target.to_owned(),
            payload,
            frame: None,
            sent: 0,
            may_be_held: false,
            taken: false,
            heard: Heard::NothingAsked,
        }
    }

    pub fn network(&self) -> &[u8] {
        &self.network
    }

    pub fn holding(&self) -> Holding {
        match &self.frame {
            None => Holding::Unsigned,
            Some(frame) => Holding::Signed {
                first: frame.body.anchor.height + 1,
                until: frame.body.until(),
                sent: self.sent,
                may_be_held: self.may_be_held,
            },
        }
    }

    /// A node told this writer that it has its frame.
    pub fn is_taken(&self) -> bool {
        self.taken
    }

    /// Its last step asked, and no node answered any of it: what failed is the way there, for any write alike.
    pub fn found_no_node(&self) -> bool {
        self.heard == Heard::NoNode
    }

    fn hears<T>(&mut self, answer: &Result<T>) {
        self.heard = match self.heard {
            Heard::NothingAsked | Heard::NoNode if came_from_no_node(answer) => Heard::NoNode,
            _ => Heard::ANode,
        };
    }

    pub fn unknown_if_a_node_may_hold_it(&self) -> Option<Landed> {
        let frame = self.frame.clone().filter(|_| self.may_be_held)?;
        Some(Landed::Unknown { frame })
    }

    /// As another writer takes it up: its frame is looked up on the first head that one hears.
    pub fn at_rest(&self) -> Self {
        Self {
            sent: 0,
            taken: false,
            heard: Heard::NothingAsked,
            ..self.clone()
        }
    }

    /// Signed now by `signer`, a key that asks its person, who is there now, before the writer that takes it up hears a
    /// head. That writer sends this frame; it signs another, by its own key, only once no block can carry this one.
    pub async fn signed_by(
        mut self,
        client: &Client,
        signer: &dyn Signer,
    ) -> std::result::Result<Self, Asked> {
        let anchor = client.anchor().await.map_err(Asked::Node)?;
        self.sign(signer, anchor).await.map_err(Asked::Unsigned)?;
        Ok(self)
    }

    async fn sign(
        &mut self,
        signer: &dyn Signer,
        anchor: Tip,
    ) -> std::result::Result<(), SignError> {
        let payload = self.payload.clone();
        let frame = wire::sign(
            signer,
            &self.network,
            anchor,
            Some(salt()),
            &self.target,
            payload,
        )
        .await?;
        self.frame = Some(frame);
        self.may_be_held = false;
        self.taken = false;
        Ok(())
    }

    fn let_go(&self, error: Error) -> Result<Landed> {
        self.unknown_if_a_node_may_hold_it().ok_or(error)
    }

    /// Its step on `tip`. Each frame it signs is `signed`, as one a node may hold, before it is sent, so whoever keeps
    /// it there signs no second one for a write its end left out. One that is not to be sent (`false`) is let go, and
    /// the next head signs another.
    pub async fn on_head<Kept: Future<Output = bool>>(
        &mut self,
        client: &Client,
        signer: &dyn Signer,
        tip: Tip,
        signed: impl Fn(Landing) -> Kept,
    ) -> Option<Landed> {
        let mut next = on_head(self.holding(), tip.height);
        self.heard = Heard::NothingAsked;
        loop {
            next = match next {
                Next::Look => {
                    let hash = self.frame.as_ref()?.body.id();
                    let found = client.tx_find(&TxFind { hash, most: 0 }).await;
                    self.hears(&found);
                    looked(self.holding(), tip.height, found)
                }
                Next::Sign => {
                    let anchor = client.anchor_near(tip).await;
                    if anchor.is_err() {
                        self.hears(&anchor);
                    }
                    let anchor = match anchor {
                        Ok(anchor) => anchor,
                        Err(Error::Another(why)) => return Some(Landed::Unsigned(SignError(why))),
                        Err(_) => return None,
                    };
                    match self.sign(signer, anchor).await {
                        Ok(()) => {
                            let once_sent = Self {
                                may_be_held: true,
                                ..self.at_rest()
                            };
                            if signed(once_sent).await {
                                Next::Send
                            } else {
                                self.frame = None;
                                Next::Wait
                            }
                        }
                        Err(refused) => return Some(Landed::Unsigned(refused)),
                    }
                }
                Next::Send => {
                    let frame = self.frame.as_ref()?;
                    self.sent = tip.height;
                    let sent = client.preconfirm(frame.encode()).await;
                    self.hears(&sent);
                    let next = after_send(&sent, self.may_be_held);
                    self.may_be_held |= a_node_may_hold_it_after(&sent);
                    self.taken |= a_node_took_it(&sent);
                    next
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
                Next::Unknown => return self.unknown_if_a_node_may_hold_it(),
            };
        }
    }
}

pub async fn land(client: &Client, signer: &dyn Signer, mut landing: Landing) -> Result<Landed> {
    use futures::StreamExt as _;
    loop {
        let opened = match client.heads_kept().await {
            Ok(mut heads) => {
                while let Some(Ok(head)) = heads.next().await {
                    let tip = Tip {
                        height: head.height,
                        id: head.id,
                    };
                    let kept_nowhere = |_| std::future::ready(true);
                    let landed = landing.on_head(client, signer, tip, kept_nowhere).await;
                    if let Some(landed) = landed {
                        return Ok(landed);
                    }
                }
                true
            }
            Err(error) if error.refused_by_the_node() => return landing.let_go(error),
            Err(_) => false,
        };
        if let Err(error) = client.answering(opened).await {
            return landing.let_go(error);
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
