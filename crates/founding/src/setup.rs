//! The setup channel a node answers under its setup code while it founds a network: the founding's state, watched, and
//! what the founder says to it. Each ask names its reader, by their languages and their app's level, and goes again
//! without to a node from before that. A node takes an ask once and answers it alone (`node_seal::channel`).

use abi::open::{Later, Open};
use ducktape_locale::Phrase;
use node_seal::SetupCode;
use node_seal::channel::Asking;
use noded_client::wire::setup::LEVEL;
use noded_client::wire::setup::Reader;
use noded_client::wire::{Setup, SetupAnswer, SetupAsk, Watching};
use noded_client::{Client, Error, SetUp, words};

pub use noded_client::wire::Said;

pub const SETUP_CODE: Phrase = crate::sentences::setup_code_is_32_letters;
const ANOTHER_VERSION: Phrase = crate::sentences::this_node_and_app_are;
const OLDER_NODE: Phrase = crate::sentences::this_node_is_older_than;
const STARTED_AGAIN: Phrase = crate::sentences::node_started_again_while_it;

/// What the node answers on its setup channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The founding's state.
    State(Setup),
    /// The node founds no network now: its founding is over.
    Over,
}

/// The setup channel as the holder of the code a node printed asks on it.
pub fn asking(code: &str) -> Result<Asking, Phrase> {
    SetupCode::parse(code)
        .map(Asking::new)
        .map_err(|_| SETUP_CODE)
}

/// Waits for the state after `watching`, in the first of `languages` the node is written in; none
/// reads English.
pub async fn watch(
    client: &Client,
    asking: &Asking,
    languages: &[String],
    watching: Watching,
) -> Result<Heard, Phrase> {
    let level = LEVEL;
    let ask = |reader| match reader {
        Some(reader) => SetupAsk::WatchFor {
            level,
            watching,
            reader,
        },
        None => SetupAsk::Watch { level, watching },
    };
    set_up(client, asking, languages, ask).await
}

/// Says `said` to the state `at`, which the node takes only while that state stands. The languages
/// that come with the names are the founding's own from then on.
pub async fn tell(
    client: &Client,
    asking: &Asking,
    languages: &[String],
    at: Watching,
    said: Said,
) -> Result<Heard, Phrase> {
    let ask = |reader| {
        let said = said.clone();
        match reader {
            Some(reader) => SetupAsk::SayFor { at, said, reader },
            None => SetupAsk::Say { at, said },
        }
    };
    set_up(client, asking, languages, ask).await
}

async fn set_up(
    client: &Client,
    asking: &Asking,
    languages: &[String],
    ask: impl Fn(Option<Open<Reader>>) -> SetupAsk,
) -> Result<Heard, Phrase> {
    let named = answered(client, asking, &ask(Some(reader(languages)))).await?;
    let last = match named {
        Asked::Unknown => answered(client, asking, &ask(None)).await?,
        named => named,
    };
    match last {
        Asked::Opened(opened) => heard(&opened),
        Asked::Over => Ok(Heard::Over),
        Asked::AnotherRun(_) => Err(STARTED_AGAIN),
        Asked::Unknown => Err(OLDER_NODE),
    }
}

fn reader(languages: &[String]) -> Open<Reader> {
    Open::of(&Reader {
        languages: languages.to_vec(),
        level: Later(LEVEL),
    })
}

async fn answered(client: &Client, asking: &Asking, ask: &SetupAsk) -> Result<Asked, Phrase> {
    let plain = abi::encode(ask);
    match asked(client, asking, &plain).await? {
        Asked::AnotherRun(run) => {
            asking
                .heard_run(&run)
                .map_err(|unnamed| words::unread(&unnamed.to_string()))?;
            asked(client, asking, &plain).await
        }
        answered => Ok(answered),
    }
}

enum Asked {
    Opened(Vec<u8>),
    AnotherRun(Vec<u8>),
    /// The founding is over: the run that ended it says so, and one begun since serves its network alone.
    Over,
    /// The node reads no ask like it and did nothing.
    Unknown,
}

async fn asked(client: &Client, asking: &Asking, plain: &[u8]) -> Result<Asked, Phrase> {
    let ask = asking
        .ask(plain)
        .map_err(|unclosed| phrase!(what_you_sent_could_not, unclosed))?;
    match client.setup(ask.closed().to_vec()).await {
        Ok(SetUp::Answered(answer)) => ask
            .open(&answer)
            .map(Asked::Opened)
            .map_err(|unopened| words::unread(&unopened.to_string())),
        Ok(SetUp::AnotherRun(run)) => Ok(Asked::AnotherRun(run)),
        Err(Error::Failed { status: 410, .. }) => Ok(Asked::Over),
        Err(Error::Failed { status: 400, .. }) => Ok(Asked::Unknown),
        Err(Error::Failed { status: 404, .. }) => match client.status().await {
            Ok(_) => Ok(Asked::Over),
            Err(Error::Failed { status: 404, .. }) => Err(OLDER_NODE),
            Err(unread) => Err(unread.said()),
        },
        Err(error) => Err(refused(error)),
    }
}

fn refused(error: Error) -> Phrase {
    match error {
        Error::Failed { status: 403, .. } => phrase!(that_setup_code_does_not),
        error => error.said(),
    }
}

fn not_taken(why: &str) -> Phrase {
    phrase!(node_did_not_take_it, why)
}

fn heard(opened: &[u8]) -> Result<Heard, Phrase> {
    let answer: SetupAnswer = abi::decode(opened).map_err(|_| ANOTHER_VERSION)?;
    match answer {
        SetupAnswer::Shown(setup) => Ok(Heard::State(setup)),
        SetupAnswer::State(earlier) => Ok(Heard::State(earlier.with_parts())),
        SetupAnswer::Refused(why) => Err(not_taken(&why)),
        _ => Err(phrase!(node_answered_something_other_than)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;
    use node_seal::channel::{Answering, Untaken};
    use noded_client::wire::setup::Named;
    use noded_client::wire::{Status, Waiting, route};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    #[test]
    fn a_setup_code_reads_as_printed_and_refuses_anything_else() {
        let minted = SetupCode::mint();
        let read = asking(&minted.to_string()).unwrap();
        assert!(*read.code() == minted);
        assert!(asking("not a code").is_err());
    }

    #[test]
    fn a_refused_setup_says_what_the_node_meant() {
        let failed = Error::Failed {
            status: 403,
            sentence: String::new(),
        };
        assert_eq!(
            refused(failed).english(),
            "That setup code doesn't match this computer."
        );
    }

    #[test]
    fn a_founding_cut_off_and_an_answer_not_taken_are_said_in_korean() {
        let cut = refused(Error::Transport(words::own("connection reset by peer")));
        assert_eq!(
            cut.said(Tongue::brought("ko")),
            "컴퓨터의 응답을 받지 못했습니다: connection reset by peer"
        );
        let answer = abi::encode(&SetupAnswer::Refused("not now".to_owned()));
        let untaken = heard(&answer).expect_err("a refusal");
        assert_eq!(
            untaken.said(Tongue::brought("ko")),
            "컴퓨터에서 요청을 거절했습니다: not now"
        );
    }

    fn setup(seen: u64) -> Setup {
        Setup {
            founding: 4,
            seen,
            progress: Vec::new(),
            waiting: Waiting::Working,
        }
    }

    #[test]
    fn the_node_answers_its_foundings_state_or_its_refusal() {
        let earlier = SetupAnswer::State(setup(2).with_parts());
        for state in [SetupAnswer::Shown(setup(2)), earlier] {
            assert_eq!(heard(&abi::encode(&state)), Ok(Heard::State(setup(2))));
        }
        let refused = abi::encode(&SetupAnswer::Refused("not now".to_owned()));
        assert_eq!(heard(&refused), Err(not_taken("not now")));
        let joined = SetupAnswer::Joined { node: vec![1] };
        assert!(
            heard(&abi::encode(&joined)).is_err_and(|why| why.english().contains("other than"))
        );
        assert!(heard(&[200, 1]).is_err_and(|why| why == ANOTHER_VERSION));
    }

    async fn sent(listener: &tokio::net::TcpListener) -> (tokio::net::TcpStream, Vec<u8>) {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap().to_lowercase();
        let asked = format!("post {} ", route::SETUP_ASK);
        assert!(head.starts_with(&asked), "{head}");
        let length = head.split("content-length: ").nth(1).unwrap();
        let length = length.split("\r\n").next().unwrap().parse().unwrap();
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.unwrap();
        (stream, body)
    }

    async fn answers(mut stream: tokio::net::TcpStream, status: &str, body: &[u8]) {
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(body).await.unwrap();
    }

    #[tokio::test]
    async fn a_reply_names_the_state_it_answers_and_an_answer_to_another_ask_is_refused() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let code = SetupCode::mint();
        let asking = asking(&code.to_string()).unwrap();
        let answering = Answering::new(code);
        let node = async {
            let (stream, first) = sent(&listener).await;
            assert!(matches!(answering.take(&first), Err(Untaken::AnotherRun)));
            answers(stream, "409 Conflict", answering.run().bytes()).await;
            let (stream, said) = sent(&listener).await;
            let (said, owed) = answering.take(&said).unwrap();
            let gone_on = owed
                .close(&abi::encode(&SetupAnswer::Shown(setup(3))))
                .unwrap();
            answers(stream, "200 OK", &gone_on).await;
            let (stream, watched) = sent(&listener).await;
            assert!(answering.take(&watched).is_ok());
            answers(stream, "200 OK", &gone_on).await;
            said
        };
        let at = setup(2).standing();
        let founder = async {
            let told = tell(&client, &asking, &[], at, Said::Restart).await;
            (told, watch(&client, &asking, &[], at).await)
        };
        let (said, (told, replayed)) = futures::future::join(node, founder).await;
        assert_eq!(told, Ok(Heard::State(setup(3))));
        let said: SetupAsk = abi::decode(&said).unwrap();
        assert_eq!(
            said,
            SetupAsk::SayFor {
                at,
                said: Said::Restart,
                reader: reader(&[]),
            }
        );
        assert!(
            replayed.is_err(),
            "the answer to an ask before this one was taken: {replayed:?}"
        );
    }

    async fn watched_at_a_node_without_setup(status: &str, body: &[u8]) -> Result<Heard, Phrase> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let asking = asking(&SetupCode::mint().to_string()).unwrap();
        let node = async {
            let (stream, _) = sent(&listener).await;
            answers(stream, "404 Not Found", b"").await;
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = [0; 1024];
            let read = stream.read(&mut head).await.unwrap();
            let asked = String::from_utf8_lossy(&head[..read]).into_owned();
            assert!(asked.contains(route::STATUS), "{asked}");
            answers(stream, status, body).await;
        };
        let watching = watch(&client, &asking, &[], setup(2).standing());
        futures::future::join(node, watching).await.1
    }

    #[tokio::test]
    async fn a_node_begun_again_since_its_founding_is_founded_and_one_on_no_network_is_older() {
        let status = abi::encode(&Status {
            network: "pond".to_owned(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: abi::Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: noded_client::wire::NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([(abi::role::IDENTITY, "identity")]),
        });
        let founded = watched_at_a_node_without_setup("200 OK", &status).await;
        assert_eq!(founded, Ok(Heard::Over));
        let unfounded = watched_at_a_node_without_setup("404 Not Found", b"").await;
        assert_eq!(unfounded, Err(OLDER_NODE));
        let unread = watched_at_a_node_without_setup("503 Service Unavailable", b"").await;
        assert!(unread.is_err_and(|why| why != OLDER_NODE));
    }

    async fn a_korean_founder_watches_then_names(
        node: impl AsyncFn(SetupAsk) -> Option<SetupAnswer>,
        asks: usize,
    ) -> (Vec<SetupAsk>, [Result<Heard, Phrase>; 2]) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let code = SetupCode::mint();
        let asking = asking(&code.to_string()).unwrap();
        let answering = Answering::new(code);
        asking.heard_run(answering.run().bytes()).unwrap();
        let serving = async {
            let mut taken = Vec::new();
            for _ in 0..asks {
                let (stream, ask) = sent(&listener).await;
                let (plain, owed) = answering.take(&ask).unwrap();
                let ask: SetupAsk = abi::decode(&plain).unwrap();
                taken.push(ask.clone());
                match node(ask).await {
                    Some(answer) => {
                        let closed = owed.close(&abi::encode(&answer)).unwrap();
                        answers(stream, "200 OK", &closed).await;
                    }
                    None => answers(stream, "400 Bad Request", b"").await,
                }
            }
            taken
        };
        let languages = ["ko-KR".to_owned(), "en-US".to_owned()];
        let founding = async {
            let at = setup(2).standing();
            let watched = watch(&client, &asking, &languages, at).await;
            let told = tell(&client, &asking, &languages, at, named()).await;
            [watched, told]
        };
        futures::future::join(serving, founding).await
    }

    fn named() -> Said {
        Said::Name(Named {
            level: LEVEL,
            network: "pond".to_owned(),
            name: "eddy".to_owned(),
        })
    }

    #[tokio::test]
    async fn every_ask_names_its_readers_languages() {
        let state = async |_: SetupAsk| Some(SetupAnswer::Shown(setup(3)));
        let (asks, heard) = a_korean_founder_watches_then_names(state, 2).await;
        assert_eq!(
            heard,
            [Ok(Heard::State(setup(3))), Ok(Heard::State(setup(3)))]
        );
        for ask in &asks {
            assert_eq!(ask.languages(), ["ko-KR", "en-US"], "{ask:?}");
            assert_eq!(ask.level(), LEVEL, "{ask:?}");
        }
        assert!(matches!(asks[0], SetupAsk::WatchFor { level: LEVEL, .. }));
        assert!(matches!(&asks[1], SetupAsk::SayFor { said, .. } if *said == named()));
    }

    #[tokio::test]
    async fn a_node_from_before_readers_is_asked_again_as_it_knows() {
        let older = async |ask: SetupAsk| {
            let known = matches!(ask, SetupAsk::Watch { .. } | SetupAsk::Say { .. });
            known.then(|| SetupAnswer::State(setup(3).with_parts()))
        };
        let (asks, heard) = a_korean_founder_watches_then_names(older, 4).await;
        assert_eq!(
            heard,
            [Ok(Heard::State(setup(3))), Ok(Heard::State(setup(3)))]
        );
        let at = setup(2).standing();
        let level = LEVEL;
        let watch = SetupAsk::Watch {
            level,
            watching: at,
        };
        assert_eq!(asks[1], watch);
        assert_eq!(asks[3], SetupAsk::Say { at, said: named() });
    }

    #[tokio::test]
    async fn a_node_that_knows_neither_ask_is_older_than_the_app() {
        let neither = async |_: SetupAsk| None;
        let (asks, heard) = a_korean_founder_watches_then_names(neither, 4).await;
        assert_eq!(asks.len(), 4);
        for heard in heard {
            assert_eq!(heard, Err(OLDER_NODE));
        }
    }
}
