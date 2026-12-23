use crate::backend::{Layer, RpcClient};
use ducktape_locale::{Both, Phrase, phrase};
use futures::StreamExt as _;
use noded_client::identity::node_error;
use noded_client::wire::{ANCHOR_WINDOW, salt, sign};
use noded_client::{Asked, Signer, words};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Qa,
    Duckpond,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    Ready,
    Confirming,
    Sending,
    Reported(Destination),
    Failed(Phrase),
}

impl Progress {
    pub(super) fn can_press(&self) -> bool {
        matches!(self, Self::Ready | Self::Confirming | Self::Failed(_))
    }

    pub(super) fn label(&self) -> Both<&'static str> {
        match self {
            Self::Ready => Both::new("Submit ticket", "오류 신고"),
            Self::Confirming => Both::new("Send", "보내기"),
            Self::Sending => Both::new("Sending…", "보내는 중…"),
            Self::Reported(Destination::Qa) => Both::new("Reported to #qa", "#qa에 신고했습니다"),
            Self::Reported(Destination::Duckpond) => {
                Both::new("Reported to duckpond", "duckpond에 신고했습니다")
            }
            Self::Failed(_) => Both::new("Retry ticket", "다시 신고"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Press {
    Previewed,
    Send,
    Ignored,
}

pub(super) struct Ticket {
    pub(super) id: String,
    pub(super) progress: Progress,
    pub(super) network: String,
    header: String,
    diagnostics: String,
}

impl Ticket {
    pub(super) fn new(network: String, header: String, diagnostics: String) -> Self {
        Self {
            id: format!("view-crash-{:032x}", rand::random::<u128>()),
            progress: Progress::Ready,
            network,
            header,
            diagnostics,
        }
    }

    pub(super) fn header(&self) -> &str {
        &self.header
    }

    pub(super) fn diagnostics(&self) -> &str {
        &self.diagnostics
    }

    pub(super) fn blocks(&self) -> Vec<conversations::Block> {
        vec![
            conversations::Block::paragraph(self.header.clone()),
            conversations::Block::Code {
                lang: None,
                text: self.diagnostics.clone(),
            },
        ]
    }

    pub(super) fn press(&mut self) -> Press {
        match self.progress {
            Progress::Ready => {
                self.progress = Progress::Confirming;
                Press::Previewed
            }
            Progress::Confirming | Progress::Failed(_) => Press::Send,
            Progress::Sending | Progress::Reported(_) => Press::Ignored,
        }
    }

    pub(super) fn cancel(&mut self) -> bool {
        let confirming = self.progress == Progress::Confirming;
        if confirming {
            self.progress = Progress::Ready;
        }
        confirming
    }
}

async fn query<Q: borsh::BorshSerialize, R: borsh::BorshDeserialize>(
    client: &RpcClient,
    signer: &dyn Signer,
    network: &str,
    program: &str,
    query: Q,
) -> Result<R, Phrase> {
    let query = abi::encode(&query);
    let bytes = client
        .query(Layer::Confirmed, signer, network.as_bytes(), program, query)
        .await
        .map_err(Asked::said)?;
    abi::decode(&bytes).map_err(|refusal| words::unread(&refusal.sentence))
}

async fn reported(
    client: &RpcClient,
    signer: &dyn Signer,
    network: &str,
    id: &str,
) -> Result<bool, Phrase> {
    let asked = conversations::Query::MessageById {
        message_id: id.to_owned(),
    };
    match query(client, signer, network, conversations::PROGRAM, asked).await? {
        conversations::Reply::Message(message) => Ok(message.is_some()),
        _ => Err(words::misanswered("conversations", network)),
    }
}

const DUCKPOND: &str = "725bcad16a1005eef8efe8db1d84ec5d58d00a6b4fd38d6446e5a3d845f71fb5";

fn pond_rooms(channels: &[chat::ChannelInfo]) -> Vec<(String, crosspond_contract::LinkId)> {
    channels
        .iter()
        .filter(|info| !info.channel.archived)
        .filter_map(|info| Some((info.channel.id.clone(), chat::pond_link(&info.channel.id)?)))
        .collect()
}

async fn ponds(
    client: &RpcClient,
    signer: &dyn Signer,
    network: &str,
    channels: &[chat::ChannelInfo],
) -> Result<Vec<(String, crosspond_contract::Link)>, Phrase> {
    let mut ponds = Vec::new();
    for (room, link) in pond_rooms(channels) {
        let asked = crosspond_contract::Query::Link { link };
        match query(client, signer, network, crosspond_contract::PROGRAM, asked).await? {
            crosspond_contract::Reply::Link(Some(row)) => ponds.push((room, row)),
            crosspond_contract::Reply::Link(None) => {}
            _ => return Err(words::misanswered("crosspond", network)),
        }
    }
    Ok(ponds)
}

fn to_duckpond(link: &crosspond_contract::Link) -> bool {
    !link.closed && abi::hex(&link.network) == DUCKPOND
}

fn destination(
    channels: Vec<chat::ChannelInfo>,
    ponds: Vec<(String, crosspond_contract::Link)>,
) -> Result<(String, Destination), Phrase> {
    match ponds.into_iter().find(|(_, link)| to_duckpond(link)) {
        Some((pond, _)) => Ok((pond, Destination::Duckpond)),
        None => Ok((qa_channel(channels)?, Destination::Qa)),
    }
}

fn qa_channel(channels: impl IntoIterator<Item = chat::ChannelInfo>) -> Result<String, Phrase> {
    let mut matches = channels
        .into_iter()
        .map(|info| info.channel)
        .filter(|channel| channel.name.rsplit('/').next() == Some("qa") && !channel.archived);
    let first = matches.next().ok_or_else(|| {
        phrase(
            "This network has no open #qa channel.",
            "이 네트워크에 열린 #qa 채널이 없습니다.",
        )
    })?;
    match matches.next() {
        None => Ok(first.id),
        Some(_) => Err(phrase(
            "This network has more than one open #qa channel.",
            "이 네트워크에 열린 #qa 채널이 둘 이상입니다.",
        )),
    }
}

pub(super) async fn send(
    client: RpcClient,
    signer: Arc<dyn Signer>,
    network: String,
    id: String,
    blocks: Vec<conversations::Block>,
) -> Result<Destination, Phrase> {
    let mut cursor = None;
    let mut channels = Vec::new();
    loop {
        let reply: chat::Reply = query(
            &client,
            &*signer,
            &network,
            chat::PROGRAM,
            chat::Query::Channels {
                page: chat::PageRequest {
                    after: cursor,
                    limit: Some(200),
                },
            },
        )
        .await?;
        let chat::Reply::Channels(page) = reply else {
            return Err(words::misanswered("chat", &network));
        };
        channels.extend(page.items);
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    let ponds = ponds(&client, &*signer, &network, &channels).await?;
    let (channel_id, reached) = destination(channels, ponds)?;
    if reported(&client, &*signer, &network, &id).await? {
        return Ok(reached);
    }
    let status = client.status().await.map_err(|error| node_error(&error))?;
    let mut heads = client
        .heads_kept()
        .await
        .map_err(|error| node_error(&error))?;
    let frame = sign(
        &*signer,
        network.as_bytes(),
        status.anchor(),
        Some(salt()),
        conversations::PROGRAM,
        abi::encode(&conversations::Op::Post {
            at: conversations::Address::of(chat::room(&channel_id)),
            message_id: id.clone(),
            blocks,
            in_timeline: false,
        }),
    )
    .await
    .map_err(|refused| refused.0)?;
    let submitted = client.preconfirm(abi::encode(&frame)).await;
    let failure = match submitted {
        Ok(receipt) => match receipt.outcome {
            abi::Outcome::Applied { .. } => None,
            abi::Outcome::Rejected(refusal) => Some(words::refused(&refusal.sentence)),
        },
        Err(error) => Some(node_error(&error)),
    };
    if reported(&client, &*signer, &network, &id).await? {
        return Ok(reached);
    }
    if let Some(error) = failure {
        return Err(error);
    }
    while let Some(head) = heads.next().await {
        let head = head.map_err(|error| node_error(&error))?;
        if reported(&client, &*signer, &network, &id).await? {
            return Ok(reached);
        }
        if head.height > status.height.saturating_add(ANCHOR_WINDOW) {
            return Err(phrase(
                "The ticket was not confirmed before its transaction expired.",
                "신고가 확정되기 전에 트랜잭션이 만료되었습니다.",
            ));
        }
    }
    Err(phrase(
        "The connection closed before the ticket was confirmed. Retry to check it.",
        "신고가 확정되기 전에 연결이 끊어졌습니다. 다시 신고를 눌러 확인하세요.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::kernel::tests::{read_request, respond};
    use commonware_cryptography::Signer as _;
    use noded_client::wire as rpc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn channel(id: &str, name: &str, archived: bool) -> chat::ChannelInfo {
        chat::ChannelInfo {
            channel: chat::ChannelRow {
                id: id.into(),
                name: name.into(),
                created_at: 0,
                post_policy: chat::PostPolicy::Open,
                owner: chat::Principal::Account(18),
                archived,
            },
            meta: Default::default(),
        }
    }

    fn link(network: abi::NetworkId, closed: bool) -> crosspond_contract::Link {
        crosspond_contract::Link {
            network,
            peer: Some(1),
            name: "duckpond".into(),
            epoch_length: 64,
            trusted: 0,
            header: None,
            next_in: 0,
            next_out: 0,
            refused: None,
            closed,
            validators: Vec::new(),
        }
    }

    #[test]
    fn a_ticket_goes_to_the_open_link_to_duckpond_and_else_to_qa() {
        let duckpond: abi::NetworkId = (0..32)
            .map(|at| u8::from_str_radix(&DUCKPOND[at * 2..at * 2 + 2], 16).unwrap())
            .collect::<Vec<u8>>()
            .try_into()
            .unwrap();
        let pond = chat::pond_channel_id(3);
        let rooms = || {
            vec![
                channel(&pond, "pond/duckpond", false),
                channel(&chat::pond_channel_id(4), "pond/elsewhere", true),
                channel("local-qa", "qa", false),
            ]
        };
        assert_eq!(pond_rooms(&rooms()), vec![(pond.clone(), 3)]);
        let to = |network, closed| vec![(pond.clone(), link(network, closed))];
        assert_eq!(
            destination(rooms(), to(duckpond, false)),
            Ok((pond.clone(), Destination::Duckpond)),
        );
        let qa = Ok(("local-qa".to_string(), Destination::Qa));
        assert_eq!(destination(rooms(), to(duckpond, true)), qa);
        assert_eq!(destination(rooms(), to([7; 32], false)), qa);
        assert_eq!(destination(rooms(), Vec::new()), qa);
    }

    #[test]
    fn reports_find_the_open_qa_name_and_refuse_an_ambiguous_destination() {
        assert_eq!(
            qa_channel([
                channel("old", "qa", true),
                channel("renamed", "qa", false),
                channel("qa", "another-room", false),
            ]),
            Ok("renamed".into()),
        );
        assert!(qa_channel([channel("old", "qa", true)]).is_err());
        assert_eq!(
            qa_channel([
                channel("filed", "engineering/qa", false),
                channel("near", "engineering/qa-old", false),
            ]),
            Ok("filed".into()),
        );
        assert!(
            qa_channel([
                channel("top", "qa", false),
                channel("filed", "engineering/qa", false),
            ])
            .is_err()
        );
        assert!(
            qa_channel([
                channel("first", "qa", false),
                channel("second", "qa", false),
            ])
            .is_err()
        );
    }

    fn ticket_blocks() -> Vec<conversations::Block> {
        Ticket::new(
            "testkit".into(),
            "View crash: chat".into(),
            "diagnostics".into(),
        )
        .blocks()
    }

    #[test]
    fn a_ticket_previews_before_it_sends_and_carries_its_diagnostics_as_code() {
        let mut ticket = Ticket::new(
            "testkit".into(),
            "View crash: chat".into(),
            "trap stack".into(),
        );
        assert_eq!(
            ticket.blocks(),
            vec![
                conversations::Block::paragraph("View crash: chat"),
                conversations::Block::Code {
                    lang: None,
                    text: "trap stack".into(),
                },
            ],
        );
        assert!(!ticket.cancel(), "nothing to cancel before the preview");
        assert_eq!(ticket.press(), Press::Previewed);
        assert_eq!(ticket.progress, Progress::Confirming);
        assert!(ticket.cancel());
        assert_eq!(ticket.progress, Progress::Ready);
        assert_eq!(ticket.press(), Press::Previewed);
        assert_eq!(ticket.press(), Press::Send);
        ticket.progress = Progress::Sending;
        assert_eq!(ticket.press(), Press::Ignored);
        assert!(!ticket.cancel());
        ticket.progress = Progress::Failed(Phrase::as_is("lost"));
        assert_eq!(
            ticket.press(),
            Press::Send,
            "a retry resends what was confirmed"
        );
        ticket.progress = Progress::Reported(Destination::Qa);
        assert_eq!(ticket.press(), Press::Ignored);
    }

    #[tokio::test]
    async fn a_ticket_waits_for_confirmation_and_a_retry_never_posts_it_twice() {
        for lose_submit_answer in [false, true] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let client = RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
            client.heard(rpc::Tip {
                height: 7,
                id: [0; 32],
            });
            let committed = Arc::new(AtomicBool::new(false));
            let submissions = Arc::new(AtomicUsize::new(0));
            let (commit, committing) = std::sync::mpsc::channel();
            let (predicted, prediction) = tokio::sync::oneshot::channel();
            let (landed, counted) = (committed.clone(), submissions.clone());
            let serving = std::thread::spawn(move || {
                let mut committing = Some(committing);
                let mut predicted = Some(predicted);
                let mut report_reads = 0;
                let mut websocket = None;
                for mut stream in listener.incoming().flatten() {
                    let mut first = [0; 64];
                    let n = stream.peek(&mut first).unwrap();
                    if first[..n].starts_with(b"GET /v1/heads") {
                        let mut socket = tokio_tungstenite::tungstenite::accept(stream).unwrap();
                        let committing = committing.take().unwrap();
                        let landed = landed.clone();
                        websocket = Some(std::thread::spawn(move || {
                            committing.recv().unwrap();
                            landed.store(true, Ordering::SeqCst);
                            socket
                                .send(tokio_tungstenite::tungstenite::Message::Binary(
                                    abi::encode(&rpc::Head {
                                        height: 8,
                                        id: [1; 32],
                                        time: 0,
                                    }),
                                ))
                                .unwrap();
                        }));
                        continue;
                    }
                    let (line, bytes) = read_request(&mut stream);
                    let route = line.split_whitespace().nth(1).unwrap();
                    let body = match route {
                        rpc::route::STATUS => abi::encode(&crate::session::tests::status(7)),
                        rpc::route::CAPABILITIES => abi::encode(&Vec::<String>::new()),
                        rpc::route::QUERY => {
                            let asked: rpc::Query = abi::decode(&bytes).unwrap();
                            assert_eq!(asked.layer, Layer::Confirmed);
                            let rpc::Ask::Signed(bytes) = asked.ask else {
                                panic!("unsigned ticket query")
                            };
                            let frame: rpc::Frame = abi::decode(&bytes).unwrap();
                            let reply = match frame.body.target == conversations::PROGRAM {
                                true => {
                                    let asked: conversations::Query =
                                        abi::decode(&frame.body.payload).unwrap();
                                    let conversations::Query::MessageById { message_id } = asked
                                    else {
                                        panic!("unexpected ticket query");
                                    };
                                    assert_eq!(message_id, "one-ticket");
                                    let answer = match landed.load(Ordering::SeqCst) {
                                        true => {
                                            report_reads += 1;
                                            let mut message = conversations::MsgRow::by(
                                                chat::Principal::Account(39),
                                            );
                                            message.message_id = message_id;
                                            message.root_key = chat::room("actual-qa").key();
                                            conversations::Reply::Message(Some(message))
                                        }
                                        false => {
                                            if counted.load(Ordering::SeqCst) == 1 {
                                                predicted.take().unwrap().send(()).unwrap();
                                            }
                                            conversations::Reply::Message(None)
                                        }
                                    };
                                    abi::encode(&answer)
                                }
                                false if frame.body.target == crosspond_contract::PROGRAM => {
                                    panic!("a network with no pond room reads no crosspond")
                                }
                                false => {
                                    let asked: chat::Query =
                                        abi::decode(&frame.body.payload).unwrap();
                                    let chat::Query::Channels { page } = asked else {
                                        panic!("unexpected ticket query");
                                    };
                                    let answer = match page.after {
                                        None => chat::Reply::Channels(chat::PageResponse {
                                            height: 7,
                                            items: vec![channel("qa", "not-qa", false)],
                                            next: Some(vec![1]),
                                        }),
                                        Some(after) => {
                                            assert_eq!(after, vec![1]);
                                            chat::Reply::Channels(chat::PageResponse {
                                                height: 7,
                                                items: vec![channel("actual-qa", "qa", false)],
                                                next: None,
                                            })
                                        }
                                    };
                                    abi::encode(&answer)
                                }
                            };
                            abi::encode(&reply)
                        }
                        rpc::route::SUBMIT => {
                            let submit: rpc::Submit = abi::decode(&bytes).unwrap();
                            let frame: rpc::Frame = abi::decode(&submit.frame).unwrap();
                            let op: conversations::Op = abi::decode(&frame.body.payload).unwrap();
                            assert_eq!(
                                op,
                                conversations::Op::Post {
                                    at: conversations::Address::of(chat::room("actual-qa")),
                                    message_id: "one-ticket".into(),
                                    blocks: ticket_blocks(),
                                    in_timeline: false,
                                }
                            );
                            assert_eq!(counted.fetch_add(1, Ordering::SeqCst), 0);
                            if lose_submit_answer {
                                landed.store(true, Ordering::SeqCst);
                                respond(&mut stream, "502 Bad Gateway", b"the reply was lost");
                                continue;
                            }
                            abi::encode(&rpc::Submitted::Preconfirmed(rpc::Receipt {
                                program: conversations::PROGRAM.into(),
                                outcome: abi::Outcome::Applied { output: vec![] },
                                events: vec![],
                                nested: vec![],
                            }))
                        }
                        _ => panic!("unexpected route {route}"),
                    };
                    respond(&mut stream, "200 OK", &body);
                    if report_reads == 2 {
                        break;
                    }
                }
                if let Some(websocket) = websocket {
                    websocket.join().unwrap();
                }
            });
            let signer: Arc<dyn Signer> =
                Arc::new(commonware_cryptography::ed25519::PrivateKey::from_seed(91));
            let reporting = tokio::spawn(send(
                client.clone(),
                signer.clone(),
                "testkit".into(),
                "one-ticket".into(),
                ticket_blocks(),
            ));
            if !lose_submit_answer {
                prediction.await.unwrap();
                assert!(
                    !reporting.is_finished(),
                    "a prediction is not a confirmed ticket"
                );
            }
            commit.send(()).unwrap();
            assert_eq!(reporting.await.unwrap(), Ok(Destination::Qa));
            let again = send(
                client,
                signer,
                "testkit".into(),
                "one-ticket".into(),
                ticket_blocks(),
            )
            .await;
            assert_eq!(again, Ok(Destination::Qa));
            assert_eq!(submissions.load(Ordering::SeqCst), 1);
            serving.join().unwrap();
        }
    }
}
