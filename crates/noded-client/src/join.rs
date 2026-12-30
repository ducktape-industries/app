//! A device joining an account by a code, as this app takes part in it: core's `device-code` asked
//! over this app's client and identity's contract crate, and what each ending is to a person.

use abi::open::Open;
use ducktape_locale::Phrase;
use futures::StreamExt as _;
use identity::{Op, Query, Reply};

use device_code::{Answer, Holder, Standing};
pub use device_code::{
    Asked, Asker, Asking, Code, Fault, Joining, Landed, Network, NewKey, Next, Request,
    fingerprint, takes_codes,
};

use crate::identity::{Unlanded, held, rejected, settled, told};
use crate::{Client, Error, Signer, words};

/// Why a device is not on the account.
pub type Unjoined = device_code::Unjoined<Failed>;

/// What the node or the key said, where identity did not refuse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// The way to the node is lost: a wait opens it again.
    Lost(Phrase),
    Said(Phrase),
}

pub fn failed(said: Phrase) -> Unjoined {
    Unjoined::Fault(Fault::Failed(Failed::Said(said)))
}

pub fn said(why: &Unjoined) -> Phrase {
    match why {
        Unjoined::BeforeCodes => phrase!(this_network_has_to_update),
        Unjoined::Misplaced => phrase!(this_app_is_older_than),
        Unjoined::Unopened => phrase!(code_typed_on_other_device),
        Unjoined::NotTaken(account, why) => {
            phrase!(
                account_did_not_take_this_device,
                account,
                why = said_of(why)
            )
        }
        Unjoined::Full => phrase!(too_many_wrong_approvals_came),
        Unjoined::Gone => phrase!(this_code_no_longer_stands),
        Unjoined::NotACode => phrase!(code_is_8_letters_and),
        Unjoined::NoneWaiting(network) => phrase!(no_device_on_network_is, network),
        Unjoined::Unread => phrase!(new_devices_key_is_of),
        Unjoined::Spent => phrase!(too_many_wrong_approvals_came_for),
        Unjoined::Stopped => phrase!(new_device_stopped_waiting_before),
        Unjoined::Elsewhere(account) => phrase!(new_device_joined_account_account, account),
        Unjoined::Fault(fault) => said_of(fault),
    }
}

fn said_of(fault: &Fault<Failed>) -> Phrase {
    match fault {
        Fault::Refused(refusal) => rejected(refusal.clone()),
        Fault::Failed(Failed::Lost(said) | Failed::Said(said)) => said.clone(),
    }
}

impl From<crate::Asked> for Fault<Failed> {
    fn from(asked: crate::Asked) -> Fault<Failed> {
        match asked {
            crate::Asked::Node(Error::Refused(refusal)) => Fault::Refused(refusal),
            crate::Asked::Unsigned(_) | crate::Asked::Node(Error::Decode(_)) => {
                Fault::Failed(Failed::Said(asked.said()))
            }
            lost => Fault::Failed(Failed::Lost(lost.said())),
        }
    }
}

impl From<Unlanded> for Fault<Failed> {
    fn from(unlanded: Unlanded) -> Fault<Failed> {
        match unlanded {
            Unlanded::Refused(refusal) => Fault::Refused(refusal),
            unlanded => Fault::Failed(Failed::Said(unlanded.said())),
        }
    }
}

/// identity on a network, as `signer`'s key speaks to it over this app's client.
pub struct Device<'a> {
    pub client: &'a Client,
    pub network: &'a str,
    pub signer: &'a dyn Signer,
    /// The key whose word lets another onto the account, where `signer`'s does not.
    pub guard: Option<&'a dyn Signer>,
}

impl Device<'_> {
    async fn told(&self, query: &Query) -> Result<Reply, crate::Asked> {
        told(self.client, self.network, query, self.signer).await
    }

    async fn land(&self, op: &Op) -> Result<Vec<u8>, Fault<Failed>> {
        Ok(settled(self.client, self.network, self.signer, op).await?)
    }

    fn misanswered(&self) -> Fault<Failed> {
        Fault::Failed(Failed::Said(words::misanswered("identity", self.network)))
    }

    fn consents(&self) -> &dyn Signer {
        self.guard.unwrap_or(self.signer)
    }
}

impl Network for Device<'_> {
    type Failed = Failed;

    fn name(&self) -> &str {
        self.network
    }

    fn scheme(&self) -> abi::Scheme {
        self.signer.scheme()
    }

    fn key(&self) -> Vec<u8> {
        self.consents().public_key()
    }

    async fn sign(&self, namespace: &[u8], message: &[u8]) -> Result<Vec<u8>, Failed> {
        let signed = self.consents().sign(namespace, message).await;
        signed.map_err(|refused| Failed::Said(refused.0))
    }

    async fn asking(&self, place: u64) -> Result<Standing, Fault<Failed>> {
        match self.told(&Query::Asking { place }).await? {
            Reply::Asking(None) => Ok(Standing::Nothing),
            Reply::Asking(Some(asking)) => Ok(standing(&asking)),
            _ => Err(self.misanswered()),
        }
    }

    async fn answer(&self, request: u64, nth: u32) -> Result<Option<Answer>, Fault<Failed>> {
        let one = Query::AskingAnswers {
            request,
            from: nth,
            limit: 1,
        };
        let answers = match self.told(&one).await {
            Ok(Reply::AskingAnswers(answers)) => answers,
            Ok(_) | Err(crate::Asked::Node(Error::Decode(_))) => return Ok(None),
            Err(asked) => return Err(asked.into()),
        };
        let answer = answers.first().and_then(Open::read);
        Ok(answer.map(|answer| Answer {
            hello: answer.hello,
            sealed: answer.sealed,
        }))
    }

    async fn holder(&self, key: &[u8]) -> Result<Option<Holder>, Fault<Failed>> {
        let held = held(self.client, self.network, key.to_vec(), self.signer).await?;
        Ok(held.map(|(account, card)| Holder {
            account,
            name: card.name,
        }))
    }

    async fn generation(&self, key: &[u8]) -> Result<u64, Fault<Failed>> {
        let of_key = Query::Generation { key: key.to_vec() };
        match self.told(&of_key).await? {
            Reply::Generation(generation) => Ok(generation),
            _ => Err(self.misanswered()),
        }
    }

    async fn ask_to_join(&self, hello: Vec<u8>) -> Result<Asked, Fault<Failed>> {
        let scheme = self.signer.scheme();
        let asked = self.land(&Op::AskToJoin { scheme, hello }).await?;
        let asked = abi::open::read::<identity::Asked>(&asked);
        let asked = asked.ok_or_else(|| self.misanswered())?;
        Ok(Asked {
            request: asked.request,
            place: asked.place,
        })
    }

    async fn answer_asking(&self, request: u64, answer: Answer) -> Result<(), Fault<Failed>> {
        let answer = Op::AnswerAsking {
            request,
            hello: answer.hello,
            sealed: answer.sealed,
        };
        self.land(&answer).await.map(drop)
    }

    async fn stop_asking(&self, request: u64) -> Result<(), Fault<Failed>> {
        self.land(&Op::StopAsking { request }).await.map(drop)
    }

    async fn watch<T>(
        &self,
        mut look: impl AsyncFnMut() -> Result<Option<T>, Fault<Failed>>,
    ) -> Result<T, Fault<Failed>> {
        let ended = |error: Error| Fault::Failed(Failed::Said(error.said()));
        loop {
            let opened = match self.client.heads_kept().await {
                Ok(mut heads) => loop {
                    match look().await {
                        Ok(Some(found)) => return Ok(found),
                        Ok(None) => {}
                        Err(Fault::Failed(Failed::Lost(_))) => break false,
                        Err(fault) => return Err(fault),
                    }
                    if !matches!(heads.next().await, Some(Ok(_))) {
                        break true;
                    }
                },
                Err(error) if error.refused_by_the_node() => return Err(ended(error)),
                Err(_) => false,
            };
            self.client.answering(opened).await.map_err(ended)?;
        }
    }
}

fn standing(asking: &Open<identity::Asking>) -> Standing {
    let Some(asking) = asking.read() else {
        return Standing::Unread;
    };
    Standing::Asks(Asking {
        request: asking.request,
        key: asking.key,
        scheme: asking.scheme,
        hello: asking.hello,
        answered: asking.answered,
        takes: asking.takes,
    })
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
