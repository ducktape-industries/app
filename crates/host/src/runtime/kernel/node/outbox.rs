//! The writes this app holds for a network until each has its outcome (`op.submit`, `op.held`), one queue a network:
//! ARCHITECTURE.md, When a write goes and How a write ends. A guest's write is a packet its home network's outbox
//! holds, and a write naming uploads (`op.put`) has the outbox end their custody once it applies.

use super::*;
use crate::runtime::roster::{Guest, Network};
use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use noded_client::Signer as _;
use noded_client::landing::{Holding, Landed, Landing};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Weak};
use tokio::sync::{mpsc, oneshot};

mod farewell;
pub(in crate::runtime::kernel) use farewell::leave;
pub(in crate::runtime) use farewell::{Farewell, farewells, farewells_under_way, say_kept};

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
    number: u64,
    by: By,
    key: Vec<u8>,
    call: methods::Call,
    answer: Option<oneshot::Sender<Answer>>,
    bulk: bool,
    a_node_may_hold_it: bool,
    stepped_on: Option<u64>,
    at_rest: Option<Going>,
}

impl Write {
    fn new(by: By, call: methods::Call, going: Going) -> Self {
        Self {
            number: 0,
            by,
            key: going.signer.public_key(),
            call,
            answer: None,
            bulk: false,
            a_node_may_hold_it: false,
            stepped_on: None,
            at_rest: Some(going),
        }
    }
}

/// What a step of a write works on; the write is without it while the step is under way.
struct Going {
    signer: backend::Seated,
    landing: Landing,
    packet: Option<Packet>,
}

/// Each write of a kind has its turn, in the order they were held, before any has a second: the last one's number, or 0.
#[derive(Default)]
struct Round(u64);

/// A step that is over: the write it was of, the head it went on, and how the write ended if it did.
struct Stepped {
    number: u64,
    on: u64,
    going: Going,
    end: Option<End>,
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
    let going = Going {
        signer,
        landing,
        packet,
    };
    let write = Write {
        answer: Some(answer),
        bulk,
        ..Write::new(By::View(Asker { program, visiting }), call, going)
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
    tip: Option<noded::Tip>,
    writes: Vec<Write>,
    ended: Vec<Ended>,
    hearers: Vec<Hearer>,
    numbered: u64,
    sending: Round,
    asking: Round,
    uploads: HashMap<Digest, u64>,
    uploaded: u64,
}

/// What woke an outbox.
enum Woke {
    /// A request's ask; `None` once no request can ask again.
    Asked(Option<Ask>),
    /// The heads feed's next item.
    Head(Answer),
    /// A step of a write is over.
    Stepped(Box<Stepped>),
}

fn tip_of(head: &[u8]) -> Option<noded::Tip> {
    let head: methods::Head = wire::decode(head).ok()?;
    Some(noded::Tip {
        height: head.height,
        id: head.id,
    })
}

async fn next_head(slot: Option<Arc<Slot<Answer>>>) -> Answer {
    match slot {
        Some(slot) => slot.take().await,
        None => std::future::pending().await,
    }
}

impl Outbox {
    fn slot(&self) -> Option<Arc<Slot<Answer>>> {
        self.heads.as_ref().map(|(_, slot)| slot.clone())
    }

    async fn run(mut self, mut asked: mpsc::UnboundedReceiver<Ask>) {
        let mut steps = FuturesUnordered::new();
        loop {
            while let Some(step) = self.set_off() {
                steps.push(step);
            }
            let woke = tokio::select! {
                ask = asked.recv() => Woke::Asked(ask),
                head = next_head(self.slot()) => Woke::Head(head),
                Some(stepped) = steps.next() => Woke::Stepped(Box::new(stepped)),
            };
            let ended = match woke {
                Woke::Asked(Some(ask)) => {
                    self.take(ask);
                    continue;
                }
                Woke::Head(Ok(head)) => {
                    self.tip = tip_of(&head).or(self.tip);
                    continue;
                }
                Woke::Stepped(stepped) => {
                    self.stepped(*stepped).await;
                    self.follow();
                    continue;
                }
                Woke::Asked(None) => None,
                Woke::Head(Err(ended)) => Some(ended),
            };
            while let Some(stepped) = steps.next().await {
                self.stepped(stepped).await;
            }
            match ended {
                Some(ended) => self.heads_ended(ended),
                None => return self.let_go_of_what_views_asked(let_go()),
            }
        }
    }

    fn set_off(&mut self) -> Option<impl Future<Output = Stepped> + use<>> {
        let (client, tip) = (self.client.clone()?, self.tip?);
        let at = (self.next(false, tip)).or_else(|| self.next(true, tip))?;
        let write = &mut self.writes[at];
        let going = write.at_rest.take()?;
        Some(step(write.number, going, client, tip))
    }

    fn next(&mut self, a_node_may_hold_it: bool, tip: noded::Tip) -> Option<usize> {
        let mut kind = (self.writes.iter().enumerate())
            .filter(move |(_, write)| write.a_node_may_hold_it == a_node_may_hold_it);
        if kind.clone().any(|(_, write)| write.at_rest.is_none()) {
            return None;
        }
        let round = match a_node_may_hold_it {
            true => &mut self.asking,
            false => &mut self.sending,
        };
        let is_due = |(_, write): &(usize, &Write)| write.stepped_on != Some(tip.height);
        let still_to_go = |due: &(usize, &Write)| is_due(due) & (due.1.number > round.0);
        let next = (kind.clone().find(still_to_go)).or_else(|| kind.find(is_due));
        round.0 = next.map_or(0, |(_, write)| write.number);
        next.map(|(at, _)| at)
    }

    async fn stepped(&mut self, stepped: Stepped) {
        let Stepped {
            number,
            on,
            going,
            end,
        } = stepped;
        let Some(at) = (self.writes.iter()).position(|write| write.number == number) else {
            return;
        };
        let write = &mut self.writes[at];
        write.a_node_may_hold_it = going.a_node_may_hold_it();
        write.stepped_on = Some(on);
        let Some(end) = end else {
            write.at_rest = Some(going);
            return;
        };
        let write = self.writes.remove(at);
        if let Ok((methods::Submitted::Applied { output, .. }, _)) = &end {
            self.applied(&write, &going, output).await;
        }
        self.end(write, going.as_its_view_reads_it(end));
    }

    fn hold(&mut self, write: Write) {
        self.numbered += 1;
        self.writes.push(Write {
            number: self.numbered,
            ..write
        });
    }

    fn take(&mut self, ask: Ask) {
        match ask {
            Ask::Hold(client, write) => {
                self.hold(*write);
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
            self.unfollow();
        }
        self.client = Some(client);
        self.follow();
    }

    fn unfollow(&mut self) {
        self.heads = None;
        self.tip = None;
    }

    fn follow(&mut self) {
        if self.writes.is_empty() {
            self.unfollow();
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

    fn heads_ended(&mut self, why: wire::Error) {
        self.unfollow();
        self.let_go_of_what_views_asked(why);
    }

    fn let_go_of_what_views_asked(&mut self, why: wire::Error) {
        let (asked, own): (Vec<Write>, Vec<Write>) = std::mem::take(&mut self.writes)
            .into_iter()
            .partition(|write| write.by.view().is_some());
        self.writes = own;
        for write in asked {
            let in_doubt = write.at_rest.as_ref().and_then(|going| {
                let unknown = going.landing.unknown_if_a_node_may_hold_it()?;
                Some(going.as_its_view_reads_it(ended(unknown)))
            });
            self.end(write, in_doubt.unwrap_or_else(|| Err(why.clone())));
        }
    }

    async fn applied(&mut self, write: &Write, going: &Going, output: &[u8]) {
        match &write.by {
            By::View(_) if going.packet.is_none() => self.end_custody(write, going).await,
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

    async fn end_custody(&mut self, applied: &Write, going: &Going) {
        let named = self.uploads_named(&applied.call.body);
        let Some(client) = self.client.clone().filter(|_| !named.is_empty()) else {
            return;
        };
        let Ok(target) = client.bound(abi::role::BLOBS).await else {
            return;
        };
        let network = going.landing.network();
        for (upload, blobs) in named {
            let taken = blob::contract::Op::Taken {
                blobs: blobs.iter().copied().map(abi::BlobId::Sha256).collect(),
            };
            let body = abi::encode(&taken);
            let going = Going {
                signer: going.signer.clone(),
                landing: Landing::new(network, &target, body.clone()),
                packet: None,
            };
            let call = methods::Call {
                target: target.clone(),
                body,
            };
            self.hold(Write::new(By::Outbox { upload, blobs }, call, going));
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
        let number = write.number;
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

async fn step(number: u64, mut going: Going, client: RpcClient, tip: noded::Tip) -> Stepped {
    let end = going.step(&client, tip).await;
    Stepped {
        number,
        on: tip.height,
        going,
        end,
    }
}

impl Going {
    fn a_node_may_hold_it(&self) -> bool {
        let holding = self.landing.holding();
        matches!(
            holding,
            Holding::Signed {
                may_be_held: true,
                ..
            }
        )
    }

    fn as_its_view_reads_it(&self, end: End) -> End {
        match self.packet {
            Some(_) => end.map(|(submitted, ran)| (as_the_guest_reads_it(submitted), ran)),
            None => end,
        }
    }

    async fn step(&mut self, client: &RpcClient, tip: noded::Tip) -> Option<End> {
        let carried_at_home = self
            .packet
            .as_ref()
            .and_then(|packet| Some((packet, packet.sent?)));
        if let Some((packet, sent)) = carried_at_home {
            return delivered(packet, sent, client).await;
        }
        let landed = self.landing.on_head(client, &self.signer, tip).await?;
        let end = ended(landed);
        let Some(packet) = &mut self.packet else {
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
