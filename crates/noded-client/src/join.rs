//! A device joining an account from another device already on it, over the network itself: the new
//! one asks and shows a code, the other answers it with a sealed consent (`device-code` says what
//! crosses the network), and each hears the other by identity's own changes.

use abi::open::Open;
use ducktape_locale::{Phrase, Tongue, phrase};
use futures::StreamExt as _;
use identity::{Admission, Asking, CONSENT_NAMESPACE, Consent, Op, Query, Reply};

pub use device_code::{Asker, Code, NewKey, fingerprint};

use crate::identity::{Unlanded, generation, held, settled, told};
use crate::wire::Layer;
use crate::{Asked, Client, Error, Signer, words};

const NO_END: u64 = u64::MAX;

/// Why a device is not on the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unjoined {
    /// The network runs an identity from before codes.
    BeforeCodes,
    /// The code an approval was sealed under is not this device's.
    Unopened,
    /// The account did not take this device's key, and why.
    Refused(u64, Phrase),
    /// This device's request took every answer it takes.
    Full,
    /// This device's request stands no more.
    Gone,
    /// What was typed is no code.
    NotACode,
    /// No device waits under the code typed, on this network.
    NoneWaiting(String),
    /// The other device's request holds what this app does not know.
    Unread,
    /// The other device's request took every answer it takes.
    Spent,
    /// The other device's request went before it joined.
    Stopped,
    /// The other device joined this account, not the approver's.
    Elsewhere(u64),
    /// What the node or the key said.
    Failed(Phrase),
}

impl Unjoined {
    pub fn said(&self) -> Phrase {
        match self {
            Unjoined::BeforeCodes => phrase(
                "This network has to update before a device can be added to an account by a code.",
                "이 네트워크가 먼저 업데이트되어야 코드로 기기를 계정에 추가할 수 있습니다.",
            ),
            Unjoined::Unopened => phrase(
                "The code typed on the other device doesn't match. Check it and type it there again.",
                "다른 기기에 입력한 코드가 맞지 않습니다. 확인하고 그 기기에 다시 입력하세요.",
            ),
            Unjoined::Refused(account, why) => {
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
            Unjoined::Failed(said) => said.clone(),
        }
    }
}

/// A new device's request, and how many of its answers were read.
pub struct Joining {
    asker: Asker,
    code: Code,
    request: u64,
    read: u32,
}

/// What a new device hears about its request.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// A device on an account let this one in.
    Consent(Consent),
    /// Answers came, and the code opens none of them.
    Unopened,
    /// This device's key is on an account: its number and name.
    Joined(u64, String),
}

impl Joining {
    pub fn of(asker: Asker, asked: identity::Asked) -> Option<Joining> {
        let code = asker.code(asked.place)?;
        Some(Joining {
            asker,
            code,
            request: asked.request,
            read: 0,
        })
    }

    pub fn code(&self) -> String {
        self.code.to_string()
    }

    pub fn request(&self) -> u64 {
        self.request
    }

    pub async fn heard(
        &mut self,
        client: &Client,
        network: &str,
        signer: &dyn Signer,
    ) -> Result<Heard, Unjoined> {
        until_told(client, async || self.look(client, network, signer).await).await?
    }

    async fn look(
        &mut self,
        client: &Client,
        network: &str,
        signer: &dyn Signer,
    ) -> Result<Option<Result<Heard, Unjoined>>, Asked> {
        let standing = standing(client, network, self.code.place(), signer).await?;
        let Some(asking) = still(standing, self.request) else {
            let account = held(client, network, signer.public_key(), signer).await?;
            return Ok(Some(match account {
                Some((number, card)) => Ok(Heard::Joined(number, card.name)),
                None => Err(Unjoined::Gone),
            }));
        };
        let unread = self.read < asking.answered;
        while self.read < asking.answered {
            let consent = self.opened(client, network, self.read, signer).await?;
            self.read += 1;
            if let Some(consent) = consent {
                return Ok(Some(Ok(Heard::Consent(consent))));
            }
        }
        Ok(match (asking.answered < asking.takes, unread) {
            (false, _) => Some(Err(Unjoined::Full)),
            (true, true) => Some(Ok(Heard::Unopened)),
            (true, false) => None,
        })
    }

    async fn opened(
        &self,
        client: &Client,
        network: &str,
        nth: u32,
        signer: &dyn Signer,
    ) -> Result<Option<Consent>, Asked> {
        let one = Query::AskingAnswers {
            request: self.request,
            from: nth,
            limit: 1,
        };
        match told(client, network, Layer::Confirmed, &one, signer).await {
            Ok(Reply::AskingAnswers(answers)) => Ok(answers
                .first()
                .and_then(Open::read)
                .and_then(|answer| self.asker.open(self.request, &answer.hello, &answer.sealed))),
            Ok(_) | Err(Asked::Node(Error::Refused(_) | Error::Decode(_))) => Ok(None),
            Err(asked) => Err(asked),
        }
    }
}

/// Whether the network's identity lets a device on by a code: one from before codes knows no such query.
pub async fn takes_codes(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
) -> Result<(), Unjoined> {
    let nobodys = 0;
    let told = standing(client, network, nobodys, signer).await;
    told.map(drop).map_err(unanswered)
}

pub async fn ask_to_join(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
) -> Result<Joining, Unjoined> {
    let asker = Asker::new(NewKey {
        network: network.as_bytes().to_vec(),
        scheme: signer.scheme(),
        key: signer.public_key(),
    });
    let ask = Op::AskToJoin {
        scheme: signer.scheme(),
        hello: asker.hello(),
    };
    let asked = settled(client, network, signer, &ask)
        .await
        .map_err(unlanded)?;
    abi::open::read(&asked)
        .and_then(|asked| Joining::of(asker, asked))
        .ok_or_else(|| Unjoined::Failed(words::misanswered("identity", network)))
}

pub async fn stop_asking(
    client: &Client,
    network: &str,
    request: u64,
    signer: &dyn Signer,
) -> Result<(), Unjoined> {
    settled(client, network, signer, &Op::StopAsking { request })
        .await
        .map(drop)
        .map_err(unlanded)
}

/// The request a typed code names: the key it would put on the account.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub code: Code,
    pub asking: Asking,
}

impl Request {
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.asking.key)
    }
}

pub async fn find_request(
    client: &Client,
    network: &str,
    code: &str,
    signer: &dyn Signer,
) -> Result<Request, Unjoined> {
    let code = Code::typed(code).ok_or(Unjoined::NotACode)?;
    match standing(client, network, code.place(), signer).await {
        Ok(Some(asking)) => asking
            .read()
            .map(|asking| Request { code, asking })
            .ok_or(Unjoined::Unread),
        Ok(None) => Err(Unjoined::NoneWaiting(network.to_owned())),
        Err(asked) => Err(unanswered(asked)),
    }
}

pub async fn approve(
    client: &Client,
    network: &str,
    account: u64,
    request: &Request,
    signer: &dyn Signer,
) -> Result<(), Unjoined> {
    let Asking {
        request: number,
        key,
        scheme,
        hello,
        ..
    } = &request.asking;
    let admission = Admission {
        network: network.as_bytes().to_vec(),
        scheme: *scheme,
        key: key.clone(),
        generation: generation(client, network, key, signer)
            .await
            .map_err(Unjoined::Failed)?,
        account,
        expires_at: NO_END,
    };
    let proof = signer
        .sign(CONSENT_NAMESPACE, &admission.preimage())
        .await
        .map_err(|refused| Unjoined::Failed(refused.0))?;
    let consent = Consent {
        key: signer.public_key(),
        account,
        expires_at: NO_END,
        proof,
    };
    let asking = NewKey {
        network: network.as_bytes().to_vec(),
        scheme: *scheme,
        key: key.clone(),
    };
    let answer = device_code::answer(&request.code, &asking, *number, hello, &consent)
        .ok_or(Unjoined::Unread)?;
    let answer = Op::AnswerAsking {
        request: *number,
        hello: answer.hello,
        sealed: answer.sealed,
    };
    match settled(client, network, signer, &answer).await {
        Ok(_) => Ok(()),
        Err(Unlanded::Refused(refusal)) if refusal.reason == abi::reason::NOT_FOUND => Ok(()),
        Err(Unlanded::Refused(refusal)) if refusal.reason == abi::reason::WRONG_STATE => {
            Err(Unjoined::Spent)
        }
        Err(failed) => Err(unlanded(failed)),
    }
}

pub async fn let_in(
    client: &Client,
    network: &str,
    account: u64,
    request: &Request,
    signer: &dyn Signer,
) -> Result<(), Unjoined> {
    until_told(client, async || {
        let place = request.code.place();
        let standing = standing(client, network, place, signer).await?;
        let stands = still(standing, request.asking.request).is_some();
        let on = held(client, network, request.asking.key.clone(), signer).await?;
        Ok(joined(on.map(|(number, _)| number), stands, account))
    })
    .await?
}

fn joined(on: Option<u64>, stands: bool, account: u64) -> Option<Result<(), Unjoined>> {
    match (on, stands) {
        (Some(number), _) if number == account => Some(Ok(())),
        (Some(number), _) => Some(Err(Unjoined::Elsewhere(number))),
        (None, true) => None,
        (None, false) => Some(Err(Unjoined::Stopped)),
    }
}

async fn standing(
    client: &Client,
    network: &str,
    place: u64,
    signer: &dyn Signer,
) -> Result<Option<Open<Asking>>, Asked> {
    let at = Query::Asking { place };
    match told(client, network, Layer::Confirmed, &at, signer).await? {
        Reply::Asking(asking) => Ok(asking),
        _ => Err(Asked::Node(Error::Decode(abi::Refusal::new(
            abi::reason::PROTOCOL,
            "identity answered something other than a request to join",
        )))),
    }
}

fn still(standing: Option<Open<Asking>>, request: u64) -> Option<Asking> {
    let asking = standing?.read()?;
    (asking.request == request).then_some(asking)
}

async fn until_told<T>(
    client: &Client,
    mut look: impl AsyncFnMut() -> Result<Option<T>, Asked>,
) -> Result<T, Unjoined> {
    let mut block_time = client.block_time();
    loop {
        let opened = match changes(client).await {
            Ok(mut changes) => loop {
                match look().await {
                    Ok(Some(told)) => return Ok(told),
                    Ok(None) => {}
                    Err(asked) if lost(&asked) => break false,
                    Err(asked) => return Err(unanswered(asked)),
                }
                if !matches!(changes.next().await, Some(Ok(_))) {
                    break true;
                }
            },
            Err(error) if error.refused_by_the_node() => {
                return Err(from_node(&error));
            }
            Err(_) => false,
        };
        let answered = client.answering(block_time, opened).await;
        block_time = Some(answered.map_err(|error| from_node(&error))?);
    }
}

async fn changes(
    client: &Client,
) -> crate::Result<impl futures::Stream<Item = crate::Result<crate::wire::Change>> + Unpin> {
    let identity = client.bound(abi::role::IDENTITY).await?;
    client.changed_keys(&identity).await
}

fn lost(asked: &Asked) -> bool {
    !matches!(
        asked,
        Asked::Unsigned(_) | Asked::Node(Error::Refused(_) | Error::Decode(_))
    )
}

fn from_node(error: &Error) -> Unjoined {
    Unjoined::Failed(error.said())
}

fn unanswered(asked: Asked) -> Unjoined {
    match asked {
        Asked::Node(Error::Refused(refusal)) => unlanded(Unlanded::Refused(refusal)),
        asked => Unjoined::Failed(asked.said()),
    }
}

fn unlanded(unlanded: Unlanded) -> Unjoined {
    match unlanded {
        Unlanded::Refused(refusal) if refusal.reason == abi::reason::INVALID_INPUT => {
            Unjoined::BeforeCodes
        }
        unlanded => Unjoined::Failed(unlanded.said()),
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
