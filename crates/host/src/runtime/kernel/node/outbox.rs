//! The writes this app holds for a network until each has its outcome (`op.submit`, `op.held`): one queue a network,
//! each write signed on the newest head heard and stepped on every head after (`noded_client::landing`). A guest's
//! write is a packet its home network sends, so the home's outbox holds it: until a home block carries it, then until
//! the home's crosspond names its result. Once a write naming uploads (`op.put`) applies, the outbox ends their
//! custody, and forgets each once that has ended too.

use super::*;
use crate::runtime::roster::{Guest, Network};
use noded_client::Signer as _;
use noded_client::landing::{Landed, Landing};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Weak};
use tokio::sync::{mpsc, oneshot};

mod farewell;
pub(in crate::runtime::kernel) use farewell::leave;
pub(in crate::runtime) use farewell::{Farewell, farewells, say_kept};

/// Whose view asks a write: its program, and the linked network it shows when it acts there as a guest.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Asker {
    program: &'static str,
    visiting: Option<abi::NetworkId>,
}

impl Asker {
    pub(super) fn on(node: &Node, program: &'static str) -> Self {
        Self {
            program,
            visiting: node.guest().map(|guest| guest.to),
        }
    }
}

/// Who asked for a write.
enum By {
    View(Asker),
    /// The outbox itself, to end the custody of these blobs of one upload; no view hears of it.
    Outbox {
        upload: u64,
        blobs: BTreeSet<Digest>,
    },
}

impl By {
    fn view(&self) -> Option<Asker> {
        match self {
            By::View(asker) => Some(*asker),
            By::Outbox { .. } => None,
        }
    }

    fn ends(&self, upload: u64, digest: &Digest) -> bool {
        match self {
            By::View(_) => false,
            By::Outbox { upload: of, blobs } => *of == upload && blobs.contains(digest),
        }
    }
}

/// One write the outbox holds until its outcome is known.
struct Write {
    by: By,
    key: Vec<u8>,
    call: methods::Call,
    signer: backend::Seated,
    landing: Landing,
    answer: Option<oneshot::Sender<Answer>>,
    bulk: bool,
    packet: Option<Packet>,
}

/// The packet a guest's write is, followed at its home network's crosspond.
struct Packet {
    home: backend::NetworkSeat,
    link: crosspond_contract::LinkId,
    sent: Option<SentPacket>,
}

/// A packet a home block carried: the frame that sent it, and its number on the link.
#[derive(Clone, Copy)]
struct SentPacket {
    frame: [u8; 32],
    until: u64,
    seq: u64,
}

/// How a write ended: what `op.submit` answers, and how many steps of a bulk ran.
type End = Result<(methods::Submitted, usize), wire::Error>;

/// An ended write whose `op.submit` had no one left to answer, kept until a view of its asker and key hears it.
struct Ended {
    number: u64,
    asker: Asker,
    key: Vec<u8>,
    end: methods::HeldEnd,
}

/// A view's `op.held`: what it asks writes as, and the key seated for it (any key when none is).
struct Hearer {
    asker: Asker,
    key: Option<Vec<u8>>,
    tell: mpsc::UnboundedSender<(u64, methods::HeldEnd)>,
}

impl Hearer {
    fn hears(&self, asker: Asker, key: &[u8]) -> bool {
        let its_own = self.asker == asker;
        let under_its_key = self.key.as_deref().is_none_or(|own| own == key);
        its_own && under_its_key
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
    /// The network holds an upload of blobs of these digests.
    Uploaded(Vec<Digest>),
}

type Digest = [u8; 32];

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

    pub(super) fn uploaded(&self, digests: Vec<Digest>) {
        let _ = self.asks().0.send(Ask::Uploaded(digests));
    }

    /// Its network is reached through this node from now on.
    pub(in crate::runtime) fn reach(&self, client: &RpcClient) {
        if let Some(asks) = self.running() {
            let _ = asks.0.send(Ask::Reach(client.clone()));
        }
    }

    fn running(&self) -> Option<Asks> {
        let asks = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        asks.as_ref().filter(|asks| !asks.0.is_closed()).cloned()
    }
}

fn unowned() -> wire::Error {
    wire::Error::new(
        refusal::NOT_CONNECTED,
        "no network holds this node's writes",
    )
}

fn unreached() -> wire::Error {
    wire::Error::new(
        refusal::NOT_CONNECTED,
        "the network that sends this write is connected to no node",
    )
}

fn let_go() -> wire::Error {
    wire::Error::new(
        refusal::HOST_FAULT,
        "the app let go of the write before a block carried it",
    )
}

pub(super) fn seat_that_signs_its_writes(node: &Node) -> Option<backend::NetworkSeat> {
    match node.guest() {
        Some(guest) => Some(guest.home_seat),
        None => node.seat.clone(),
    }
}

pub(super) fn network_that_sends_its_writes(node: &Node) -> Result<Arc<Network>, wire::Error> {
    let network = match node.guest() {
        Some(guest) => guest.home(),
        None => node.on.get(),
    };
    network.ok_or_else(unowned)
}

fn signer_of(seat: &backend::NetworkSeat) -> Result<backend::Seated, wire::Error> {
    seat.seated_signer().map_err(backend::unsigned)
}

struct Sender {
    network: Weak<Network>,
    asks: Asks,
    seat: backend::NetworkSeat,
    key: Vec<u8>,
    guest: Option<Guest>,
    node_once_let_go: Option<RpcClient>,
}

impl Sender {
    fn of(node: &Node) -> Result<Self, wire::Error> {
        let seat = seat_that_signs_its_writes(node).ok_or_else(locked)?;
        let key = signer_of(&seat)?.public_key();
        let network = network_that_sends_its_writes(node)?;
        Ok(Self {
            network: Arc::downgrade(&network),
            asks: network.outbox.asks(),
            seat,
            key,
            guest: node.guest(),
            node_once_let_go: None,
        })
    }

    fn signer(&self) -> Result<backend::Seated, wire::Error> {
        let signer = signer_of(&self.seat)?;
        match signer.public_key() == self.key {
            true => Ok(signer),
            false => Err(locked()),
        }
    }

    fn hold(self, write: Write) -> Result<(), wire::Error> {
        let hold = |on: Option<&RpcClient>| {
            let node = on
                .or(self.node_once_let_go.as_ref())
                .ok_or_else(unreached)?;
            let ask = Ask::Hold(node.clone(), Box::new(write));
            self.asks.0.send(ask).map_err(|_| let_go())
        };
        match self.network.upgrade() {
            Some(network) => network.with_client(hold),
            None => hold(None),
        }
    }
}

pub(super) async fn hold(node: Node, program: &'static str, call: methods::Call) -> Answer {
    hold_write(Sender::of(&node)?, node, program, call, false).await
}

pub(super) async fn hold_bulk(node: Node, program: &'static str, call: methods::Call) -> Answer {
    hold_write(Sender::of(&node)?, node, program, call, true).await
}

async fn hold_write(
    sender: Sender,
    node: Node,
    program: &'static str,
    call: methods::Call,
    bulk: bool,
) -> Answer {
    let signer = sender.signer()?;
    let visiting = sender.guest.as_ref().map(|guest| guest.to);
    let (landing, packet) = match sender.guest.clone() {
        Some(guest) => {
            let home = sender.network.upgrade();
            let home = home.and_then(|home| home.reached_client());
            let (home, _) = home.ok_or_else(unreached)?;
            let (landing, packet) = packet_from_the_home_network(&node, &home, guest, &call)
                .await
                .map_err(unsent)?;
            (landing, Some(packet))
        }
        None => (
            Landing::new(node.network.as_bytes(), &call.target, call.body.clone()),
            None,
        ),
    };
    let (answer, answered) = oneshot::channel();
    let write = Write {
        by: By::View(Asker { program, visiting }),
        key: signer.public_key(),
        landing,
        call,
        signer,
        answer: Some(answer),
        bulk,
        packet,
    };
    sender.hold(write)?;
    answered.await.unwrap_or_else(|_| Err(let_go()))
}

fn unsent(refusal: wire::Error) -> wire::Error {
    match transport_failed(&refusal) {
        true => wire::Error::new(refusal::RPC_CLIENT, refusal.message),
        false => refusal,
    }
}

async fn packet_from_the_home_network(
    node: &Node,
    home: &RpcClient,
    guest: Guest,
    call: &methods::Call,
) -> Result<(Landing, Packet), wire::Error> {
    let roles = node.client.status().await.map_err(refused)?.roles;
    let port = roles
        .iter()
        .find(|(_, program)| *program == &call.target)
        .map(|(role, _)| role.to_owned())
        .ok_or_else(|| {
            let said = format!(
                "{} fills no role, so a linked network's packet can't reach it",
                call.target
            );
            wire::Error::new(abi::reason::UNAUTHORIZED, said)
        })?;
    let crosspond = home.bound(abi::role::CROSSPOND).await;
    let send = crosspond_contract::Op::Send {
        to: guest.link,
        port,
        op: call.body.clone(),
        deadline: None,
    };
    let landing = Landing::new(
        guest.home_seat.network().as_bytes(),
        &crosspond.map_err(refused)?,
        abi::encode(&send),
    );
    let packet = Packet {
        home: guest.home_seat,
        link: guest.link,
        sent: None,
    };
    Ok((landing, packet))
}

pub(super) async fn hear(
    seat: Option<backend::NetworkSeat>,
    outbox: WeakAsks,
    asker: Asker,
    mut items: Items,
) {
    let key = match &seat {
        Some(seat) => seat.seated_key().await.ok(),
        None => None,
    };
    let (tell, mut told) = mpsc::unbounded_channel();
    let (now, answered) = oneshot::channel();
    ask(&outbox, Ask::Hear(Hearer { asker, key, tell }, now));
    let Ok((first, numbers)) = answered.await else {
        items.last(let_go());
        return;
    };
    if !items.send(Ok(wire::encode(&first))).await {
        return;
    }
    ask(&outbox, Ask::Heard(numbers));
    while let Some((number, end)) = told.recv().await {
        let item = Ok(wire::encode(&methods::Held::Ended(end)));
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

/// One network's outbox: the node it reaches, the heads it follows while it holds a write, its writes in order, the
/// ends it keeps, and each uploaded blob whose custody it has not ended, by the number of its upload.
#[derive(Default)]
struct Outbox {
    client: Option<RpcClient>,
    heads: Option<Heads>,
    writes: Vec<Write>,
    ended: Vec<Ended>,
    hearers: Vec<Hearer>,
    numbered: u64,
    uploads: HashMap<Digest, u64>,
    uploaded: u64,
}

/// What woke an outbox.
enum Woke {
    /// A request's ask; `None` once no request can ask again.
    Asked(Option<Ask>),
    /// The heads feed's next item.
    Head(Answer),
}

fn tip_of(head: &[u8]) -> Option<noded::Tip> {
    let head: methods::Head = wire::decode(head).ok()?;
    Some(noded::Tip {
        height: head.height,
        id: head.id,
    })
}

impl Outbox {
    fn slot(&self) -> Option<Arc<Slot<Answer>>> {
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
                Woke::Asked(None) => return self.let_go_of_what_views_asked(let_go()),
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
            Ask::Uploaded(digests) => {
                self.uploaded += 1;
                let numbered = digests.into_iter().map(|digest| (digest, self.uploaded));
                self.uploads.extend(numbered);
            }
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
            .filter(|write| (write.by.view()).is_some_and(|asker| hearer.hears(asker, &write.key)))
            .map(|write| write.call.clone())
            .collect();
        let kept: Vec<&Ended> = self
            .ended
            .iter()
            .filter(|ended| hearer.hears(ended.asker, &ended.key))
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
                return self.let_go_of_what_views_asked(ended);
            }
        };
        let (Some(tip), Some(client)) = (tip_of(&head), self.client.clone()) else {
            return;
        };
        self.pass(&client, tip).await;
        self.follow();
    }

    fn let_go_of_what_views_asked(&mut self, why: wire::Error) {
        let (asked, own): (Vec<Write>, Vec<Write>) = std::mem::take(&mut self.writes)
            .into_iter()
            .partition(|write| write.by.view().is_some());
        self.writes = own;
        for write in asked {
            let end = match write.landing.unknown_if_a_node_may_hold_it() {
                Some(unknown) => ended(unknown),
                None => Err(why.clone()),
            };
            self.end(write, end);
        }
    }

    async fn pass(&mut self, client: &RpcClient, tip: noded::Tip) {
        let mut at = 0;
        while at < self.writes.len() {
            match step(&mut self.writes[at], client, tip).await {
                Some(end) => {
                    let write = self.writes.remove(at);
                    if let Ok((methods::Submitted::Applied { output, .. }, _)) = &end {
                        self.applied(client, &write, output).await;
                    }
                    self.end(write, end);
                }
                None => at += 1,
            }
        }
    }

    async fn applied(&mut self, client: &RpcClient, write: &Write, output: &[u8]) {
        match &write.by {
            By::View(_) if write.packet.is_none() => self.end_custody(client, write).await,
            By::View(_) => {}
            By::Outbox { upload, blobs } => {
                let taken = abi::decode::<u64>(output).unwrap_or_default();
                let all_ended = taken == blobs.len() as u64;
                if all_ended {
                    self.uploads
                        .retain(|digest, of| of != upload || !blobs.contains(digest));
                }
            }
        }
    }

    async fn end_custody(&mut self, client: &RpcClient, applied: &Write) {
        let named = self.uploads_named(&applied.call.body);
        if named.is_empty() {
            return;
        }
        let Ok(target) = client.bound(abi::role::BLOBS).await else {
            return;
        };
        let network = applied.landing.network();
        for (upload, blobs) in named {
            let taken = blob::contract::Op::Taken {
                blobs: blobs.iter().copied().map(abi::BlobId::Sha256).collect(),
            };
            let body = abi::encode(&taken);
            self.writes.push(Write {
                by: By::Outbox { upload, blobs },
                key: applied.key.clone(),
                landing: Landing::new(network, &target, body.clone()),
                call: methods::Call {
                    target: target.clone(),
                    body,
                },
                signer: applied.signer.clone(),
                answer: None,
                bulk: false,
                packet: None,
            });
        }
    }

    /// The uploaded blobs `body` names whose custody no write is ending yet, those of each upload together, so no op
    /// ending custody outgrows the `Put` that began it.
    fn uploads_named(&self, body: &[u8]) -> BTreeMap<u64, BTreeSet<Digest>> {
        let mut named: BTreeMap<u64, BTreeSet<Digest>> = BTreeMap::new();
        for at in body.windows(size_of::<Digest>()) {
            let Some((digest, upload)) = self.uploads.get_key_value(at) else {
                continue;
            };
            let ending = self
                .writes
                .iter()
                .any(|write| write.by.ends(*upload, digest));
            if !ending {
                named.entry(*upload).or_default().insert(*digest);
            }
        }
        named
    }

    fn end(&mut self, mut write: Write, answer: End) {
        let Some(asker) = write.by.view() else {
            return;
        };
        let answer = match write.packet {
            Some(_) => answer.map(|(submitted, ran)| (as_the_guest_reads_it(submitted), ran)),
            None => answer,
        };
        let encoded = match write.bulk {
            true => answer
                .clone()
                .and_then(|(submitted, ran)| bulked(submitted, ran))
                .map(|bulked| wire::encode(&bulked)),
            false => answer
                .clone()
                .map(|(submitted, _)| wire::encode(&submitted)),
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
            .retain(|hearer| match hearer.hears(asker, &write.key) {
                true => hearer.tell.send((number, end.clone())).is_ok(),
                false => !hearer.tell.is_closed(),
            });
        if !answered {
            self.ended.push(Ended {
                number,
                asker,
                key: write.key,
                end,
            });
        }
    }
}

async fn step(write: &mut Write, client: &RpcClient, tip: noded::Tip) -> Option<End> {
    let carried_at_home = write
        .packet
        .as_ref()
        .and_then(|packet| Some((packet, packet.sent?)));
    if let Some((packet, sent)) = carried_at_home {
        return delivered(packet, sent, client).await;
    }
    let landed = write.landing.on_head(client, &write.signer, tip).await?;
    let end = ended(landed);
    let Some(packet) = &mut write.packet else {
        return Some(end);
    };
    let (frame, until, output) = match end {
        Ok((
            methods::Submitted::Applied {
                frame,
                until,
                output,
            },
            _,
        )) => (frame, until, output),
        end => return Some(end),
    };
    match abi::decode::<u64>(&output) {
        Ok(seq) => {
            packet.sent = Some(SentPacket { frame, until, seq });
            None
        }
        Err(_) => Some(Ok((methods::Submitted::InDoubt { frame, until }, 0))),
    }
}

async fn delivered(packet: &Packet, sent: SentPacket, home: &RpcClient) -> Option<End> {
    use crosspond_contract::{Query, Reply, Status};
    let SentPacket { frame, until, seq } = sent;
    let asked = Query::Status {
        to: packet.link,
        seq,
    };
    let confirmed = noded::Layer::Confirmed;
    let answer = super::super::super::roster::crosspond(home, &packet.home, confirmed, &asked);
    let status = match answer.await {
        Ok(Reply::Status(status)) => status,
        Ok(_) => None,
        Err(unanswered) => {
            let unanswered = unanswered.of(ducktape_locale::Tongue::English);
            tracing::debug!(target: "ducktape::app", %unanswered, "a sent packet's status not answered");
            return None;
        }
    };
    let refused = |refusal: wire::Error| methods::Submitted::Refused {
        frame,
        until,
        refusal,
    };
    let submitted = match status {
        Some(Status::Pending) | None => return None,
        Some(Status::Done(Ok(output))) => methods::Submitted::Applied {
            frame,
            until,
            output,
        },
        Some(Status::Done(Err(refusal))) => {
            refused(wire::Error::new(refusal.reason, refusal.sentence))
        }
        Some(Status::Refused { reason }) => refused(wire::Error::new(
            reason,
            "the linked network refused the packet",
        )),
        Some(Status::Closed) => methods::Submitted::InDoubt { frame, until },
    };
    Some(Ok((submitted, 0)))
}

/// A guest's `until`: no height of the network it is on says more than the answer does.
const NO_HEIGHT_HERE: u64 = 0;

fn as_the_guest_reads_it(submitted: methods::Submitted) -> methods::Submitted {
    use methods::Submitted::{Applied, InDoubt, Refused};
    let until = NO_HEIGHT_HERE;
    match submitted {
        Applied { frame, output, .. } => Applied {
            frame,
            until,
            output,
        },
        Refused { frame, refusal, .. } => Refused {
            frame,
            until,
            refusal,
        },
        InDoubt { frame, .. } => InDoubt { frame, until },
    }
}

fn ended(landed: Landed) -> End {
    match landed {
        Landed::Carried { frame, located } => Ok(carried(&frame, &located)),
        Landed::Refused { refusal, .. } => Err(wire::Error::new(refusal.reason, refusal.sentence)),
        Landed::Unknown { frame } => {
            let (frame, until) = (frame.body.id(), frame.body.until());
            Ok((methods::Submitted::InDoubt { frame, until }, 0))
        }
        Landed::Unsigned(refused) => Err(crate::backend::unsigned(refused)),
    }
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
