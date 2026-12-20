//! The writes this app holds for a network until a block carries each (`op.submit`, `op.held`): one queue a network,
//! each write signed on the newest head heard and stepped on every head after (`noded_client::landing`).

use super::*;
use noded_client::Signer as _;
use noded_client::landing::{Landed, Landing};
use tokio::sync::{mpsc, oneshot};

/// One write the outbox holds until a block carries it or the node refuses it.
struct Write {
    program: &'static str,
    key: Vec<u8>,
    call: methods::Call,
    signer: backend::Seated,
    landing: Landing,
    answer: Option<oneshot::Sender<Answer>>,
    bulk: bool,
}

/// An ended write whose `op.submit` had no one left to answer, kept until a view of its program and key hears it.
struct Ended {
    number: u64,
    program: &'static str,
    key: Vec<u8>,
    end: methods::HeldEnd,
}

/// A view's `op.held`: its program, and the key seated for it (any key when none is).
struct Hearer {
    program: &'static str,
    key: Option<Vec<u8>>,
    tell: mpsc::UnboundedSender<(u64, methods::HeldEnd)>,
}

impl Hearer {
    fn hears(&self, program: &str, key: &[u8]) -> bool {
        let of_its_program = self.program == program;
        let under_its_key = self.key.as_deref().is_none_or(|own| own == key);
        of_its_program && under_its_key
    }
}

type Now = oneshot::Sender<(methods::Held, Vec<u64>)>;

/// What a request asks of its network's outbox.
enum Ask {
    /// Hold this write, reaching the network through this node.
    Hold(RpcClient, Box<Write>),
    /// Reach the network through this node from now on.
    Reach(RpcClient),
    /// A view's `op.held` begins: answered its first item and the numbers of the ends in it.
    Hear(Hearer, Now),
    /// A view heard the ends of these numbers.
    Heard(Vec<u64>),
}

/// What a request asks its network's outbox through.
#[derive(Clone)]
pub(super) struct Asks(mpsc::UnboundedSender<Ask>);

impl Asks {
    pub(super) fn downgrade(&self) -> WeakAsks {
        WeakAsks(self.0.downgrade())
    }
}

/// An `op.held` subscription's way to its network's outbox, which keeps the outbox no longer than the network does.
pub(super) struct WeakAsks(mpsc::WeakUnboundedSender<Ask>);

/// A network's outbox as its `runtime::Network` holds it: started at its first ask, ended with the network.
#[derive(Default)]
pub(in crate::runtime) struct WriteQueue(Mutex<Option<Asks>>);

impl WriteQueue {
    pub(super) fn asks(&self) -> Asks {
        let mut asks = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(running) = asks.as_ref().filter(|asks| !asks.0.is_closed()) {
            return running.clone();
        }
        let (sender, asked) = mpsc::unbounded_channel();
        rt::task::spawn(Outbox::default().run(asked));
        let sender = Asks(sender);
        *asks = Some(sender.clone());
        sender
    }

    fn running(&self) -> Option<Asks> {
        let asks = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        asks.as_ref().filter(|asks| !asks.0.is_closed()).cloned()
    }
}

pub(super) const UNOWNED: &str = "no network holds this node's writes";

pub(super) fn unowned() -> wire::Error {
    wire::Error::new(refusal::NOT_CONNECTED, UNOWNED)
}

fn let_go() -> wire::Error {
    wire::Error::new(
        refusal::HOST_FAULT,
        "the app let go of the write before a block carried it",
    )
}

pub(super) async fn hold(
    asks: Asks,
    node: Node,
    program: &'static str,
    call: methods::Call,
) -> Answer {
    hold_write(asks, node, program, call, false).await
}

pub(super) async fn hold_bulk(
    asks: Asks,
    node: Node,
    program: &'static str,
    call: methods::Call,
) -> Answer {
    hold_write(asks, node, program, call, true).await
}

async fn hold_write(
    asks: Asks,
    node: Node,
    program: &'static str,
    call: methods::Call,
    bulk: bool,
) -> Answer {
    let signer = node.seat()?.seated_signer()?;
    let (answer, answered) = oneshot::channel();
    let write = Write {
        program,
        key: signer.public_key(),
        landing: Landing::new(node.network.as_bytes(), &call.target, call.body.clone()),
        call,
        signer,
        answer: Some(answer),
        bulk,
    };
    let held = asks.0.send(Ask::Hold(node.client.clone(), Box::new(write)));
    drop(asks);
    if held.is_err() {
        return Err(let_go());
    }
    answered.await.unwrap_or_else(|_| Err(let_go()))
}

pub(super) fn reached(node: &Node) {
    let running = node.on.get().and_then(|network| network.outbox.running());
    if let Some(asks) = running {
        let _ = asks.0.send(Ask::Reach(node.client.clone()));
    }
}

pub(super) async fn hear(
    seat: Option<backend::NetworkSeat>,
    outbox: WeakAsks,
    program: &'static str,
    mut items: Items,
) {
    let key = match &seat {
        Some(seat) => seat.seated_key().await.ok(),
        None => None,
    };
    let (tell, mut told) = mpsc::unbounded_channel();
    let (now, answered) = oneshot::channel();
    ask(&outbox, Ask::Hear(Hearer { program, key, tell }, now));
    let Ok((first, numbers)) = answered.await else {
        items.last(let_go());
        return;
    };
    if !items.send(Ok(methods::encode(&first))).await {
        return;
    }
    ask(&outbox, Ask::Heard(numbers));
    while let Some((number, end)) = told.recv().await {
        let item = Ok(methods::encode(&methods::Held::Ended(end)));
        if !items.send(item).await {
            return;
        }
        ask(&outbox, Ask::Heard(vec![number]));
    }
}

fn ask(outbox: &WeakAsks, ask: Ask) {
    if let Some(asks) = outbox.0.upgrade() {
        let _ = asks.send(ask);
    }
}

/// One network's outbox: the node it reaches, the heads it follows while it holds a write, its writes in order, and the ends it keeps.
#[derive(Default)]
struct Outbox {
    client: Option<RpcClient>,
    heads: Option<Heads>,
    writes: Vec<Write>,
    ended: Vec<Ended>,
    hearers: Vec<Hearer>,
    numbered: u64,
}

/// What woke an outbox.
enum Woke {
    /// A request's ask; `None` once no request can ask again.
    Asked(Option<Ask>),
    /// The heads feed's next item.
    Head(Answer),
}

fn tip_of(head: &[u8]) -> Option<noded::Tip> {
    let head: methods::Head = methods::decode(head).ok()?;
    Some(noded::Tip {
        height: head.height,
        id: head.id,
    })
}

impl Outbox {
    fn slot(&self) -> Option<std::sync::Arc<Slot<Answer>>> {
        self.heads.as_ref().map(|(_, slot)| slot.clone())
    }

    async fn run(mut self, mut asked: mpsc::UnboundedReceiver<Ask>) {
        loop {
            let woke = match self.slot() {
                Some(slot) => tokio::select! {
                    ask = asked.recv() => Woke::Asked(ask),
                    head = slot.take() => Woke::Head(head),
                },
                None => Woke::Asked(asked.recv().await),
            };
            match woke {
                Woke::Asked(None) => return,
                Woke::Asked(Some(ask)) => self.take(ask),
                Woke::Head(head) => self.heard(head).await,
            }
        }
    }

    fn take(&mut self, ask: Ask) {
        match ask {
            Ask::Hold(client, write) => {
                self.writes.push(*write);
                self.reach(client);
            }
            Ask::Reach(client) => self.reach(client),
            Ask::Hear(hearer, now) => self.hear(hearer, now),
            Ask::Heard(numbers) => self.ended.retain(|ended| !numbers.contains(&ended.number)),
        }
    }

    fn reach(&mut self, client: RpcClient) {
        let moved = self
            .client
            .as_ref()
            .is_none_or(|reached| reached.endpoint() != client.endpoint());
        if moved {
            self.heads = None;
        }
        self.client = Some(client);
        self.follow();
    }

    fn follow(&mut self) {
        if self.writes.is_empty() {
            self.heads = None;
            return;
        }
        if self.heads.is_none() {
            self.heads = self.client.as_ref().map(heads_feed);
        }
    }

    fn hear(&mut self, hearer: Hearer, now: Now) {
        let holding = self
            .writes
            .iter()
            .filter(|write| hearer.hears(write.program, &write.key))
            .map(|write| write.call.clone())
            .collect();
        let kept: Vec<&Ended> = self
            .ended
            .iter()
            .filter(|ended| hearer.hears(ended.program, &ended.key))
            .collect();
        let numbers = kept.iter().map(|ended| ended.number).collect();
        let ended = kept.into_iter().map(|ended| ended.end.clone()).collect();
        let first = methods::Held::Now { holding, ended };
        if now.send((first, numbers)).is_ok() {
            self.hearers.push(hearer);
        }
    }

    async fn heard(&mut self, head: Answer) {
        let head = match head {
            Ok(head) => head,
            Err(ended) => {
                self.heads = None;
                while !self.writes.is_empty() {
                    self.end(0, Err(ended.clone()));
                }
                return;
            }
        };
        let (Some(tip), Some(client)) = (tip_of(&head), self.client.clone()) else {
            return;
        };
        self.pass(&client, tip).await;
        self.follow();
    }

    async fn pass(&mut self, client: &RpcClient, tip: noded::Tip) {
        let mut at = 0;
        while at < self.writes.len() {
            match step(&mut self.writes[at], client, tip).await {
                Some(end) => self.end(at, end),
                None => at += 1,
            }
        }
    }

    fn end(&mut self, at: usize, answer: Result<(methods::Submitted, usize), wire::Error>) {
        let mut write = self.writes.remove(at);
        let encoded = match write.bulk {
            true => answer
                .clone()
                .and_then(|(submitted, ran)| bulked(submitted, ran))
                .map(|bulked| methods::encode(&bulked)),
            false => answer
                .clone()
                .map(|(submitted, _)| methods::encode(&submitted)),
        };
        let answer = answer.map(|(submitted, _)| submitted);
        let answered = write
            .answer
            .take()
            .is_some_and(|waiting| waiting.send(encoded).is_ok());
        self.numbered += 1;
        let number = self.numbered;
        let end = methods::HeldEnd {
            call: write.call,
            answer,
        };
        self.hearers
            .retain(|hearer| match hearer.hears(write.program, &write.key) {
                true => hearer.tell.send((number, end.clone())).is_ok(),
                false => !hearer.tell.is_closed(),
            });
        if !answered {
            self.ended.push(Ended {
                number,
                program: write.program,
                key: write.key,
                end,
            });
        }
    }
}

async fn step(
    write: &mut Write,
    client: &RpcClient,
    tip: noded::Tip,
) -> Option<Result<(methods::Submitted, usize), wire::Error>> {
    let landed = write.landing.on_head(client, &write.signer, tip).await?;
    Some(match landed {
        Landed::Carried { frame, located } => Ok(carried(&frame, &located)),
        Landed::Refused { refusal, .. } => Err(wire::Error::new(refusal.reason, refusal.sentence)),
        Landed::Unsigned(refused) => Err(wire::Error::new(refusal::SESSION_LOCKED, refused.0)),
    })
}

fn carried(frame: &noded::Frame, located: &noded::Located) -> (methods::Submitted, usize) {
    let (id, until) = (frame.body.id(), frame.body.until());
    let receipt = located.tx.receipt.as_ref();
    let ran = receipt.map_or(0, |receipt| receipt.nested.len());
    let submitted = match receipt.map(|receipt| &receipt.outcome) {
        Some(abi::Outcome::Applied { output }) => methods::Submitted::Applied {
            frame: id,
            until,
            output: output.clone(),
        },
        Some(abi::Outcome::Rejected(refusal)) => methods::Submitted::Refused {
            frame: id,
            until,
            refusal: wire::Error::new(refusal.reason.clone(), refusal.sentence.clone()),
        },
        None => methods::Submitted::InDoubt { frame: id, until },
    };
    (submitted, ran)
}

pub(super) fn bulked(
    submitted: methods::Submitted,
    ran: usize,
) -> Result<methods::Bulked, wire::Error> {
    match submitted {
        methods::Submitted::Applied {
            frame,
            until,
            output,
        } => match methods::decode::<Vec<Vec<u8>>>(&output) {
            Ok(outputs) => Ok(methods::Bulked::Applied {
                frame,
                until,
                outputs,
            }),
            Err(error) => Err(wire::Error::new(
                refusal::NODE_FAILED,
                format!("a $bulk receipt's output is not its steps' outputs: {error}"),
            )),
        },
        methods::Submitted::Refused {
            frame,
            until,
            refusal,
        } => match ran.checked_sub(1) {
            Some(step) => Ok(methods::Bulked::Refused {
                frame,
                until,
                step: step as u32,
                refusal,
            }),
            None => Err(refusal),
        },
        methods::Submitted::InDoubt { frame, until } => {
            Ok(methods::Bulked::InDoubt { frame, until })
        }
    }
}

#[cfg(test)]
mod tests;
