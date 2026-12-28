//! A device joining an account by a code, as this app takes part in it: core's `device-code` asked
//! over this app's client and identity's contract crate, and what each ending is to a person.

use abi::open::Open;
use ducktape_locale::{Phrase, Tongue, phrase};
use futures::StreamExt as _;
use identity::{Op, Query, Reply};

use device_code::{Answer, Holder, Standing};
pub use device_code::{
    Asked, Asker, Asking, Code, Fault, Joining, Landed, Network, NewKey, Next, Request,
    fingerprint, takes_codes,
};

use crate::identity::{Unlanded, held, rejected, settled, told};
use crate::wire::Layer;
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
        Unjoined::BeforeCodes => phrase(
            "This network has to update before a device can be added to an account by a code.",
            "이 네트워크가 먼저 업데이트되어야 코드로 기기를 계정에 추가할 수 있습니다.",
        ),
        Unjoined::Misplaced => phrase(
            "This app is older than the network, so no device would find its code. Update this app, then try again.",
            "이 앱이 네트워크보다 오래되어 다른 기기가 이 코드를 찾지 못합니다. 이 앱을 업데이트한 뒤 다시 시도하세요.",
        ),
        Unjoined::Unopened => phrase(
            "The code typed on the other device doesn't match. Check it and type it there again.",
            "다른 기기에 입력한 코드가 맞지 않습니다. 확인하고 그 기기에 다시 입력하세요.",
        ),
        Unjoined::NotTaken(account, why) => {
            let why = said_of(why);
            let (english, korean) = (why.of(Tongue::English), why.of(Tongue::Korean));
            phrase(
                format!(
                    "Account {account} did not take this device: {english} Approve it there again."
                ),
                format!(
                    "계정 {account}번이 이 기기를 받지 않았습니다: {korean} 그 기기에서 다시 승인하세요."
                ),
            )
        }
        Unjoined::Full => phrase(
            "Too many wrong approvals came for this code. Make a new one.",
            "이 코드로 잘못된 승인이 너무 많이 왔습니다. 새 코드를 만드세요.",
        ),
        Unjoined::Gone => phrase(
            "This code no longer stands on the network. Make a new one.",
            "이 코드는 이제 네트워크에 없습니다. 새 코드를 만드세요.",
        ),
        Unjoined::NotACode => phrase(
            "A code is 8 letters and digits, like KQ4M-9XPT.",
            "코드는 KQ4M-9XPT처럼 영문자와 숫자 8자리입니다.",
        ),
        Unjoined::NoneWaiting(network) => phrase(
            format!(
                "No device on {network} is waiting on that code. Check it, and that the app on the new device is up to date."
            ),
            format!(
                "{network}에 그 코드로 기다리는 기기가 없습니다. 코드를 확인하고, 새 기기의 앱이 최신인지도 확인하세요."
            ),
        ),
        Unjoined::Unread => phrase(
            "The new device's key is of a kind this app doesn't know. Update this app, then try again.",
            "새 기기의 키는 이 앱이 모르는 종류입니다. 이 앱을 업데이트한 뒤 다시 시도하세요.",
        ),
        Unjoined::Spent => phrase(
            "Too many wrong approvals came for that code. Make a new one on the new device.",
            "그 코드로 잘못된 승인이 너무 많이 왔습니다. 새 기기에서 새 코드를 만드세요.",
        ),
        Unjoined::Stopped => phrase(
            "The new device stopped waiting before it joined. Type the code it shows now.",
            "새 기기가 계정에 들어오기 전에 기다리기를 멈췄습니다. 새 기기에 지금 나온 코드를 입력하세요.",
        ),
        Unjoined::Elsewhere(account) => phrase(
            format!("The new device joined account {account}, not yours."),
            format!("새 기기가 내 계정이 아니라 계정 {account}번에 들어갔습니다."),
        ),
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
}

impl Device<'_> {
    async fn told(&self, layer: Layer, query: &Query) -> Result<Reply, crate::Asked> {
        told(self.client, self.network, layer, query, self.signer).await
    }

    async fn land(&self, op: &Op) -> Result<Vec<u8>, Fault<Failed>> {
        Ok(settled(self.client, self.network, self.signer, op).await?)
    }

    fn misanswered(&self) -> Fault<Failed> {
        Fault::Failed(Failed::Said(words::misanswered("identity", self.network)))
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
        self.signer.public_key()
    }

    async fn sign(&self, namespace: &[u8], message: &[u8]) -> Result<Vec<u8>, Failed> {
        let signed = self.signer.sign(namespace, message).await;
        signed.map_err(|refused| Failed::Said(refused.0))
    }

    async fn asking(&self, place: u64) -> Result<Standing, Fault<Failed>> {
        match self
            .told(Layer::Confirmed, &Query::Asking { place })
            .await?
        {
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
        let answers = match self.told(Layer::Confirmed, &one).await {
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
        match self.told(Layer::Preconfirmed, &of_key).await? {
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
        let mut block_time = self.client.block_time();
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
            let answered = self.client.answering(block_time, opened).await;
            block_time = Some(answered.map_err(ended)?);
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
