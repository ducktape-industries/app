//! What this device asks of a network's other computers over links of its own: one halo a network,
//! beside the one that reaches its node. The first thing asked of a computer has a link proven and
//! introduced; it ends for good, and all of them once another account is seated here (`are_of`).

use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::Arc;

use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::ed25519::PublicKey;
use halo::{Class, Halo, Seat};
use noded_client::LaneSaid;
use noded_client::wire::LaneCall;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{AbortHandle, JoinHandle, JoinSet};

use super::{Node, lane_numbered_by_its_far_end, reached_where_coordinators_say, seats};

const PIECE_BYTES: usize = 16 << 10;

/// The proof this device shows a computer, made as it seeks a link to it.
pub type Proving = Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send>>;

pub(crate) struct Calling {
    pub(crate) call: LaneCall,
    pub(crate) proving: Proving,
    pub(crate) tells_if_linked: oneshot::Sender<mpsc::Receiver<LaneSaid>>,
}

pub(crate) struct Computers {
    chain: String,
    proofs: Vec<Vec<u8>>,
    calls: mpsc::UnboundedSender<(Calling, Vec<Seat>)>,
    answering: JoinHandle<()>,
}

impl Drop for Computers {
    fn drop(&mut self) {
        self.answering.abort();
    }
}

impl Computers {
    pub(crate) fn over(halo: Halo, node: &Node) -> Computers {
        let (calls, called) = mpsc::unbounded_channel();
        Computers {
            chain: node.access.chain.clone(),
            proofs: node.proofs.clone(),
            calls,
            answering: tokio::spawn(answering(Arc::new(halo), called)),
        }
    }

    pub(crate) fn are_of(&self, node: &Node) -> bool {
        self.chain == node.access.chain && self.proofs == node.proofs
    }

    pub(crate) fn have_a_socket(&self) -> bool {
        !self.calls.is_closed()
    }

    pub(crate) fn call(&self, calling: Calling, node: &Node) {
        let introducing = seats(&node.access.coordinators);
        let _ = self.calls.send((calling, introducing));
    }
}

struct Computer {
    linked: watch::Receiver<bool>,
    linking: AbortHandle,
}

async fn answering(halo: Arc<Halo>, mut called: mpsc::UnboundedReceiver<(Calling, Vec<Seat>)>) {
    let mut computers: HashMap<PublicKey, Computer> = HashMap::new();
    let mut tasks = JoinSet::new();
    let mut socket_lost = std::pin::pin!(halo.endpoint_lost());
    loop {
        let (calling, introducing) = tokio::select! {
            Some(calling) = called.recv() => calling,
            Some(_) = tasks.join_next() => continue,
            () = &mut socket_lost => return,
        };
        let Calling {
            call,
            proving,
            tells_if_linked,
        } = calling;
        let Ok(key) = PublicKey::decode(Copying(call.node.as_slice())) else {
            continue;
        };
        let sought = computers
            .get(&key)
            .filter(|computer| !computer.linking.is_finished());
        let Some(computer) = sought else {
            let (tells, linked) = watch::channel(false);
            let linking = linked_once(halo.clone(), key.clone(), proving, introducing, tells);
            let linking = tasks.spawn(linking);
            computers.insert(key, Computer { linked, linking });
            continue;
        };
        let is_linked = *computer.linked.borrow();
        if is_linked {
            list_since_no_other_lane_opens(&halo, &call.lane);
            tasks.spawn(carried(halo.clone(), key, call, tells_if_linked));
        }
    }
}

async fn linked_once(
    halo: Arc<Halo>,
    computer: PublicKey,
    proving: Proving,
    introducing: Vec<Seat>,
    linked: watch::Sender<bool>,
) {
    let Some(proof) = proving.await else {
        return;
    };
    halo.prove(&computer, Some(proof));
    let held_until_the_link_ends = halo.peering().peers();
    let computers_seat = || [reached_where_coordinators_say(computer.clone())];
    held_until_the_link_ends.hold(computers_seat(), introducing);
    if let Err(unmet) = halo.sought(&computer).await {
        tracing::debug!(%computer, ?unmet, "no link of this device's own to a computer opened");
        return;
    }
    held_until_the_link_ends.hold(computers_seat(), Vec::new());
    tracing::info!(%computer, "this device is linked to a computer without its node");
    linked.send_replace(true);
    halo.strayed(&computer).await;
    tracing::info!(%computer, "this device's own link to a computer ended");
}

fn list_since_no_other_lane_opens(halo: &Halo, name: &str) {
    let mut lanes = halo.plane().enabled();
    let is_listed = lanes.iter().any(|lane| lane.name == name);
    if !is_listed {
        lanes.push(lane_numbered_by_its_far_end(name));
        halo.plane().lanes(lanes);
    }
}

async fn carried(
    halo: Arc<Halo>,
    computer: PublicKey,
    call: LaneCall,
    tells_if_linked: oneshot::Sender<mpsc::Receiver<LaneSaid>>,
) {
    let opened = async {
        let plane = halo.plane();
        let opening = plane.open_relayed(&call.lane, &computer, Class::Client, &call.meta);
        let mut stream = opening.await?;
        stream.write_all(&call.body).await?;
        stream.shutdown().await?;
        Ok::<_, halo::Error>(stream)
    };
    let mut stream = match opened.await {
        Ok(stream) => Box::pin(stream),
        Err(error) => {
            tracing::debug!(%computer, lane = call.lane, %error, "a lane did not open over this device's own link");
            return;
        }
    };
    let (says, heard) = mpsc::channel(1);
    let mut is_heard = tells_if_linked.send(heard).is_ok();
    while is_heard {
        let mut piece = Vec::with_capacity(PIECE_BYTES);
        let read = tokio::select! {
            read = stream.read_buf(&mut piece) => read,
            () = says.closed() => return,
        };
        let Some(said) = said_by_the_far_end(read, piece) else {
            return;
        };
        let goes_on = matches!(said, LaneSaid::Bytes(_));
        is_heard = says.send(said).await.is_ok() && goes_on;
    }
}

fn said_by_the_far_end(read: io::Result<usize>, piece: Vec<u8>) -> Option<LaneSaid> {
    const THE_LINK_ENDED: io::ErrorKind = io::ErrorKind::NotConnected;
    match read {
        Ok(0) => Some(LaneSaid::Finished),
        Ok(_) => Some(LaneSaid::Bytes(piece)),
        Err(error) if error.kind() == THE_LINK_ENDED => None,
        Err(error) => Some(LaneSaid::Broken(error.to_string())),
    }
}

#[cfg(test)]
mod tests;
