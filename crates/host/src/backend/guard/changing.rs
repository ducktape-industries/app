//! What a person changes on the app's page about it (`session::Checks`): how this device checks them, and which keys of
//! their account sign only then. One press is one change, in this order: whoever is checked here already is checked again,
//! the keys change on the network, and only then is the choice kept on the device. So a change that the person or the
//! network turned down leaves everything as it was, and the page never says what no key does.
use abi::bulk::{Bulk, PROGRAM as BULK, Step};
use abi::open::Open;
use futures::StreamExt as _;
use identity_contract::Op::SetGuards;
use noded_client::identity::{account_by_number, recovery_keys, settled_at};
use validators::{Query as Asks, Reply as Answers};

use super::*;
use crate::backend::identity::settled_seated;

/// An account, and how this device reads it and signs for it.
#[derive(Clone)]
pub struct At {
    pub client: RpcClient,
    pub seat: NetworkSeat,
    pub account: u64,
}

/// What the network says of an account's keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountKeys {
    pub all: Vec<Key>,
    /// Those that sign only once their person was checked. `None` where the network's identity knows of no such keys.
    pub guards: Option<Vec<Key>>,
    /// Those that words on paper hold.
    pub words: Vec<Vec<u8>>,
    /// Whether a computer of the account votes for it by its own key, which it no longer may from the first guard on.
    pub a_computer_votes: bool,
}

/// What a press changes about the keys that sign only once their person was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// This device's becomes the first of them, with those `beside` it.
    Joins {
        beside: Vec<Vec<u8>>,
    },
    /// One of the kind that the choice takes comes in place of this device's.
    Swaps,
    Ends(Vec<Vec<u8>>),
}

/// How this device checks its person is from now on as `chosen`, and the keys of their account follow.
pub async fn change(at: Option<&At>, chosen: CheckChosen, keys: Change) -> Result<(), Phrase> {
    match (at, keys) {
        (Some(at), Change::Joins { beside }) => at.joins(&chosen, beside).await?,
        (Some(at), Change::Swaps) => at.swaps(&chosen).await?,
        (Some(at), Change::Ends(ending)) => at.ends(&chosen, ending).await?,
        (at, _) => is_them(at, &chosen).await?,
    }
    choose(chosen).await;
    Ok(())
}

fn why() -> Phrase {
    phrase!(change_how_ducktape_checks_its_you)
}

/// Whoever holds a device that checks its person is checked before the check changes. One that has found nobody yet and
/// keeps no key has nothing of theirs to undo. Until they chose, a check stands here as it does anywhere: the app asks
/// them to choose as they open it, which checked them just now.
async fn is_them(at: Option<&At>, chosen: &CheckChosen) -> Result<(), Phrase> {
    let now = now().await;
    let asks_at_open = now.has_found && now.chosen.at_open == Some(true);
    let has_a_key = match at {
        Some(at) => !at.whose().kept().await?.is_empty(),
        None => false,
    };
    let keys = os().person_keys().filter(|_| asks_at_open || has_a_key);
    let Some(keys) = keys else {
        return Ok(());
    };
    let question = Question {
        why: why().said(os().tongue()).to_string(),
        by_passcode: chosen.way == CheckWay::Passcode,
        stands: if now.is_chosen { ANEW } else { STANDS },
    };
    keys.finds(question).await.map_err(unchecked)
}

impl At {
    pub fn whose(&self) -> Whose<'_> {
        Whose {
            chain: self.seat.chain(),
            account: self.account,
        }
    }

    pub async fn keys(&self) -> Result<AccountKeys, Phrase> {
        let (client, network) = (&self.client, self.seat.network());
        let reader = self.seat.query_signer();
        let identity = client.bound(abi::role::IDENTITY).await;
        let identity = identity.map_err(|error| error.said())?;
        let (held, guards, words, a_computer_votes) = futures::join!(
            account_by_number(client, network, self.account, &*reader),
            known(client, (network, &identity), self.account, &*reader),
            recovery_keys(client, network, self.account, &*reader),
            self.a_computer_votes(),
        );
        let guards = guards.map_err(|refusal| noded_client::words::refused(&refusal.message))?;
        let words = words?.unwrap_or_default();
        Ok(AccountKeys {
            all: held?.keys().to_vec(),
            guards,
            words: words.into_iter().map(|words| words.key).collect(),
            a_computer_votes,
        })
    }

    /// Tells `moved` once the network's identity is heard, and each time it writes something from then on, until nobody
    /// hears it. One lost is opened again at the next block.
    pub async fn follow(self, moved: async_channel::Sender<()>) {
        let client = &self.client;
        let Ok(mut blocks) = client.heads_kept().await else {
            return;
        };
        loop {
            let identity = client.bound(abi::role::IDENTITY).await.unwrap_or_default();
            match client.changed_keys(&identity).await {
                Ok(mut changes) => loop {
                    if let Err(async_channel::TrySendError::Closed(())) = moved.try_send(()) {
                        return;
                    }
                    if !matches!(changes.next().await, Some(Ok(_))) {
                        break;
                    }
                },
                Err(error) if error.refused_by_the_node() => return,
                Err(_) => {}
            }
            if blocks.next().await.is_none() {
                return;
            }
        }
    }

    /// A network whose validators don't say who votes for them has nobody to tell of it.
    async fn a_computer_votes(&self) -> bool {
        let reader = self.seat.query_signer();
        let answer = self.client.role_query(
            noded_client::wire::Layer::Confirmed,
            &*reader,
            self.seat.network().as_bytes(),
            abi::role::VALIDATORS,
            abi::encode(&Asks::Voters),
        );
        match answer
            .await
            .ok()
            .and_then(|answer| abi::decode(&answer).ok())
        {
            Some(Answers::Voters(voters)) => (voters.iter())
                .filter_map(Open::read)
                .any(|voter| voter.votes == Some(self.account)),
            _ => false,
        }
    }

    /// What signs for the account here, by its guards as they are now.
    async fn signs(&self) -> Result<By, Phrase> {
        let guards = of(&self.client, &self.seat, self.account).await?;
        By::of(guards, self.whose()).await
    }

    /// The key that is seated here signs it: no guard stands beside it yet.
    async fn joins(&self, chosen: &CheckChosen, beside: Vec<Vec<u8>>) -> Result<(), Phrase> {
        if now().await.ways.is_empty() {
            // a browser has no key of its own, and a passkey among them is its check
            let keys = SetGuards {
                keys: beside,
                guards: true,
            };
            let seated = self.seat.seated_signer().map_err(|refusal| refusal.0)?;
            let named = settled(&self.client, self.seat.network(), &seated, &keys).await;
            return named.map(drop).map_err(Unlanded::said);
        }
        let joining = self.joining(beside, chosen, ANEW).await?;
        let named = settled_seated(&self.client, &self.seat, &joining.op).await;
        joining.came(named).await
    }

    async fn joining(
        &self,
        beside: Vec<Vec<u8>>,
        chosen: &CheckChosen,
        stands: Duration,
    ) -> Result<Joining, Phrase> {
        let (client, seat) = (&self.client, &self.seat);
        let joining = joining(client, seat, self.whose(), beside, Some(chosen), stands).await;
        joining.map_err(|unmade| unmade.why)
    }

    /// The new key comes and the old one goes in one op that the old one signs: from the first guard on no other key can
    /// name one, and for no moment does the account have none here.
    async fn swaps(&self, chosen: &CheckChosen) -> Result<(), Phrase> {
        let guard = match self.signs().await? {
            By::Here(guard) => guard.turned_to(chosen.way),
            // somebody ended it meanwhile
            By::TheSeat => return is_them(Some(self), chosen).await,
            By::Elsewhere(keys) => return Err(elsewhere(&keys)),
        };
        let signer = guard.checked(&why(), ANEW).await.map_err(Unsigned::said)?;
        let old = match &guard.held {
            Held::OfThisDevice(old) if old.key.by_passcode != chosen.passcode_approves => old,
            _ => return Ok(()),
        };
        let joining = self.joining(Vec::new(), chosen, STANDS).await?;
        let leaves = Op::RemoveKey {
            account: self.account,
            key: old.key.public.clone(),
        };
        let identity = self.client.bound(abi::role::IDENTITY).await;
        let identity = identity.map_err(|error| error.said())?;
        let steps = [&joining.op, &leaves].map(|op| Step {
            target: identity.clone(),
            payload: abi::encode(op),
            fills: Vec::new(),
        });
        let bulk = abi::encode(&Bulk {
            steps: steps.into(),
        });
        let network = self.seat.network();
        let swapped = settled_at(&self.client, network, &*signer, BULK, bulk).await;
        joining.came(swapped).await?;
        old.forget().await;
        Ok(())
    }

    async fn ends(&self, chosen: &CheckChosen, ending: Vec<Vec<u8>>) -> Result<(), Phrase> {
        let guard = match self.signs().await? {
            By::Here(guard) => guard.turned_to(chosen.way),
            By::TheSeat => return is_them(Some(self), chosen).await,
            By::Elsewhere(keys) => return Err(elsewhere(&keys)),
        };
        let signer = guard.checked(&why(), ANEW).await.map_err(Unsigned::said)?;
        let ends = SetGuards {
            keys: ending,
            guards: false,
        };
        let network = self.seat.network();
        let ended = settled(&self.client, network, &*signer, &ends).await;
        ended.map(drop).map_err(Unlanded::said)
    }

    /// Asks their person, on the devices that approve for the account, to let this one do so too.
    pub async fn asks_to_join(&self) -> Result<(), Phrase> {
        let (client, seat) = (&self.client, &self.seat);
        let approvals = client.bound(abi::role::APPROVALS).await;
        let approvals = approvals.map_err(|error| error.said())?;
        let identity = client.bound(abi::role::IDENTITY).await;
        let identity = identity.map_err(|error| error.said())?;
        let page = Some(identity::link::APPROVALS);
        let from = crate::runtime::link_to(seat.chain(), &identity, page);
        let here = now().await;
        let joining = self.joining(Vec::new(), &here.chosen, ANEW).await?;
        let device = label(&here);
        let lets = phrase!(let_device_approve_as_you, device);
        let t = os().tongue();
        let why = [lets, phrase!(it_checks_you_there_too)].map(|line| line.said(t).to_string());
        let asked = approvals_trait::Op::AskToSign(approvals_trait::ToSign {
            target: approvals_trait::Target::Op {
                program: identity,
                op: abi::encode(&joining.op),
            },
            why: why.join("\n"),
            signers: vec![self.account],
            from: from.unwrap_or_default(),
        });
        let asked = program::within::Sealed::of::<approvals_trait::Op>(&asked).bytes();
        let seated = seat.seated_signer().map_err(|refusal| refusal.0)?;
        let sent = settled_at(client, seat.network(), &seated, &approvals, asked).await;
        joining.came(sent).await
    }
}

impl Guard {
    /// This one, asking first for the way its person just picked where that one opens it: a face that fails is no reason
    /// to keep them from picking the passcode instead.
    fn turned_to(&self, way: CheckWay) -> Self {
        match self.others.contains(&way) {
            true => self.by(way),
            false => self.clone(),
        }
    }
}
