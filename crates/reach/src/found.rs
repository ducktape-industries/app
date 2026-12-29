//! A network reached by its link. This device goes straight to the computer it last knew there, where an account of the
//! network holds the key it links by. Else, or where that computer does not answer, it asks the network's introducers
//! which computer runs it now, and one of them carries a first link there once something is asked of the network. The
//! network is one, however many bases this device asks it at (`Leading`).

use std::convert::Infallible;
use std::future::pending;

use abi::role::halo::Coordinator;
use finding::{Known, Sought, Turned};
use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use halo::{Located, Unasked, Unfound};
use noded_client::is_offline;
use noded_client::ways::At;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub sought: Sought,
    pub introducers: Vec<Coordinator>,
    /// The computer an introducer named last.
    pub computer: Option<[u8; 32]>,
    /// An account there holds the key this device links by, so the network's computers link with it directly.
    pub let_in: bool,
}

impl Network {
    fn leads_as(&self, other: &Network) -> bool {
        self.let_in == other.let_in && self.introducers == other.introducers
    }
}

/// How far a network reached by its link has come, the newest card that opened it, and the bases it is asked at.
pub struct Finding {
    pub reaching: watch::Receiver<Reaching>,
    pub known: watch::Receiver<Option<Known>>,
    pub leading: Leading,
}

/// A base a network is asked at, and what answers at the address it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub url: String,
    pub at: At,
}

/// The bases that lead to one network, for as long as this is held.
pub struct Leading {
    opener: Arc<dyn ways::Opener>,
    from: Vec<Base>,
}

impl Leading {
    pub(crate) fn by(opener: Arc<dyn ways::Opener>) -> Leading {
        Leading {
            opener,
            from: Vec::new(),
        }
    }

    pub fn from(&mut self, bases: Vec<Base>) {
        let before = std::mem::replace(&mut self.from, bases);
        let left = |was: &&Base| !self.from.iter().any(|now| now.url == was.url);
        for base in before.iter().filter(left) {
            ways::release(&base.url, &self.opener);
        }
        for base in self.from.iter().filter(|now| !before.contains(now)) {
            ways::hold(&base.url, self.opener.clone(), base.at);
        }
    }

    pub fn bases(&self) -> &[Base] {
        &self.from
    }

    pub fn leads_from(&self, url: &str) -> bool {
        self.from.iter().any(|base| base.url == url)
    }
}

impl Drop for Leading {
    fn drop(&mut self) {
        self.from(Vec::new());
    }
}

/// Why no introducer led to the network, the most telling reason where they differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Nowhere {
    /// No introducer answered.
    Unasked,
    /// The introducer leads nobody there: its operator lets it carry no links.
    Uncarried,
    /// No network is registered by this link.
    Unknown,
    /// None of the network's computers answers the introducer.
    Away,
    /// What the introducer named is not the network this device goes by.
    Another,
}

impl Nowhere {
    fn of(unfound: &[(PublicKey, Unfound)]) -> Nowhere {
        let each = unfound.iter().map(|(introducer, why)| {
            tracing::info!(%introducer, %why, "an introducer led to no network");
            match why {
                Unfound::Unasked(why) => Nowhere::unasked(why),
                Unfound::Strange(_) => Nowhere::Another,
            }
        });
        each.max().unwrap_or(Nowhere::Unasked)
    }

    fn unasked(why: &Unasked) -> Nowhere {
        match why {
            Unasked::Unreached(_) | Unasked::Older | Unasked::Cut(_) => Nowhere::Unasked,
            Unasked::Turned(Turned::Unknown) => Nowhere::Unknown,
            Unasked::Turned(Turned::Away) | Unasked::Unlinked(_) => Nowhere::Away,
            Unasked::Turned(Turned::Uncarried) => Nowhere::Uncarried,
            Unasked::Turned(_) => Nowhere::Unasked,
        }
    }
}

/// The introducers nothing linked this device with. Any other said what it had to say, or is too old to be asked.
fn unreached(unfound: &[(PublicKey, Unfound)]) -> Vec<PublicKey> {
    let never_asked = unfound
        .iter()
        .filter(|(_, why)| matches!(why, Unfound::Unasked(Unasked::Unreached(_))));
    never_asked.map(|(key, _)| key.clone()).collect()
}

fn led_to(unfound: &[(PublicKey, Unfound)], was_offline: bool) -> Reaching {
    let is_unanswered = unreached(unfound).len() == unfound.len();
    match was_offline && !unfound.is_empty() && is_unanswered {
        true => Reaching::Offline,
        false => Reaching::Nowhere(Nowhere::of(unfound)),
    }
}

pub(crate) struct Bound {
    pub(crate) known: watch::Receiver<Network>,
    pub(crate) opened: mpsc::UnboundedReceiver<Opening>,
    pub(crate) again: Arc<Notify>,
    pub(crate) found: watch::Sender<Option<Known>>,
}

pub(crate) fn seats(introducers: &[Coordinator]) -> Vec<Seat> {
    let listed = introducers
        .iter()
        .map(|introducer| (introducer.key.as_slice(), introducer.at.as_str()));
    reached_at(listed)
}

/// Reaches one network for as long as it is held, by one halo after another as [`super::kept`] does.
pub(crate) async fn kept(
    context: runtime::Context,
    identity: PrivateKey,
    bound: Bound,
    sockets: impl Fn() -> io::Result<Sockets>,
    report: watch::Sender<Reaching>,
) {
    let Bound {
        mut known,
        mut opened,
        again,
        found,
    } = bound;
    let mut turn = 0_u64;
    let mut another = move || {
        turn += 1;
        let context = context.child("halo").with_attribute("turn", turn);
        let lanes = vec![lane_numbered_by_its_far_end(halo_lane::LANE)];
        let halo = sockets().and_then(|on| halo_on(&context, &identity, on, Some(lanes)));
        halo.map(Arc::new)
    };
    let to = To::default();
    let mut begun = another();
    loop {
        let halo = match begun {
            Ok(halo) => halo,
            Err(error) => {
                report.send_replace(Reaching::Unstarted(why(&error)));
                return;
            }
        };
        let latest = known.clone();
        let next = tokio::select! {
            () = halo.endpoint_lost() => {
                tracing::warn!("the halo that reaches a network lost its socket");
                None
            }
            () = accepting(&mut opened, &halo, &to, &report) => return,
            never = led(&halo, &mut known, &to, &report, &found) => match never {},
            next = outlived(&again, &halo, &to, &latest, &report, &mut another) => Some(next),
        };
        report.send_replace(Reaching::Seeking);
        begun = next.unwrap_or_else(&mut another);
    }
}

/// The halo that follows `halo` once the app is back from the background and `halo` no longer carries.
async fn outlived(
    again: &Notify,
    halo: &Halo,
    to: &To,
    known: &watch::Receiver<Network>,
    report: &watch::Sender<Reaching>,
    another: &mut impl FnMut() -> io::Result<Arc<Halo>>,
) -> io::Result<Arc<Halo>> {
    loop {
        again.notified().await;
        let next = another()?;
        let linked = *report.borrow() == Reaching::Linked;
        let Some(node) = to.node().filter(|_| linked) else {
            return Ok(next);
        };
        next.coordinate(seats(&known.borrow().introducers));
        next.peer([reached_where_coordinators_say(node.clone())]);
        if !carries_before(halo, &next, &node).await {
            return Ok(next);
        }
    }
}

struct Way<'a> {
    halo: &'a Halo,
    network: &'a Network,
    introducers: Vec<Seat>,
    to: &'a To,
    report: &'a watch::Sender<Reaching>,
}

async fn led(
    halo: &Halo,
    known: &mut watch::Receiver<Network>,
    to: &To,
    report: &watch::Sender<Reaching>,
    found: &watch::Sender<Option<Known>>,
) -> Infallible {
    loop {
        let network = known.borrow_and_update().clone();
        let way = Way {
            halo,
            network: &network,
            introducers: seats(&network.introducers),
            to,
            report,
        };
        halo.coordinate(way.introducers.iter().cloned());
        let last = network.computer.as_ref();
        let last = last.and_then(|key| PublicKey::decode(Copying(key.as_slice())).ok());
        if let Some(computer) = last.filter(|_| network.let_in)
            && way.links(&computer).await.is_ok()
        {
            way.stays(&computer, known).await;
            continue;
        }
        let asked: Vec<PublicKey> = way
            .introducers
            .iter()
            .map(|seat| seat.key.clone())
            .collect();
        let began_offline = is_offline();
        let located = match halo.look_up(&asked, &network.sought).await {
            Ok(located) => located,
            Err(unfound) => {
                let was_offline = began_offline || is_offline();
                let now = led_to(&unfound, was_offline);
                way.waits(now, &unreached(&unfound), known).await;
                continue;
            }
        };
        found.send_replace(Some(located.known.clone()));
        if !network.let_in {
            way.named(&located, known).await;
            continue;
        }
        match way.links(&located.computer).await {
            Ok(()) => way.stays(&located.computer, known).await,
            Err(unmet) if turned_down(&unmet) => way.named(&located, known).await,
            Err(unmet) => {
                let at = |key: &PublicKey| named_at(&way.introducers, key);
                let steps = unmet.iter().map(|(key, step)| (at(key), *step)).collect();
                let unreached = unmet.iter().filter(|(_, step)| *step == Unmet::Unreached);
                let unreached: Vec<_> = unreached.map(|(key, _)| key.clone()).collect();
                let now = came_to(steps, is_offline());
                way.waits(now, &unreached, known).await;
            }
        }
    }
}

fn turned_down(unmet: &[(PublicKey, Unmet)]) -> bool {
    unmet.iter().any(|(_, step)| *step == Unmet::Declined)
}

fn named_at(introducers: &[Seat], key: &PublicKey) -> String {
    let seat = introducers.iter().find(|seat| seat.key == *key);
    let at = seat.and_then(|seat| seat.halo.clone());
    at.unwrap_or_else(|| key.to_string())
}

impl Way<'_> {
    /// Links with a computer that knows this device's key, with nobody between the two.
    async fn links(&self, computer: &PublicKey) -> Result<(), Vec<(PublicKey, Unmet)>> {
        self.to.leads(computer);
        self.halo
            .peer([reached_where_coordinators_say(computer.clone())]);
        self.halo.sought_directly(computer).await
    }

    /// Stays until the link to `computer` ends.
    async fn stays(&self, computer: &PublicKey, known: &mut watch::Receiver<Network>) {
        let mut introducers = self.introducers.clone();
        loop {
            self.halo.coordinate(Vec::new());
            tokio::select! {
                () = self.halo.unlinked(computer) => break,
                () = met_again(self.halo, computer, &introducers, self.report) => {}
                Ok(()) = known.changed() => {
                    introducers = seats(&known.borrow_and_update().introducers);
                }
            }
        }
        self.report.send_replace(Reaching::Seeking);
    }

    /// Asks nothing of the computer an introducer named until something is asked of the network, then has the
    /// introducer carry a link there, and another once that one ended. A computer that turned down a device it let in
    /// before has none carried, until that device is known to be out: what one that is in says never goes by an
    /// introducer.
    async fn named(&self, located: &Located, known: &mut watch::Receiver<Network>) {
        let Located {
            introducer,
            computer,
            known: card,
        } = located;
        let genesis = card.card.founding.genesis();
        let is_out = !self.network.let_in;
        self.to.leads(computer);
        loop {
            self.report.send_replace(Reaching::Named);
            tokio::select! {
                () = self.to.asked(), if is_out => {}
                () = self.leads_otherwise(known) => return self.lets_itself_in(),
            }
            let carried = self.halo.introduced_by(introducer, genesis, computer).await;
            if let Err(why) = carried {
                tracing::info!(%introducer, %why, "an introducer carried no link");
                let nowhere = Reaching::Nowhere(Nowhere::unasked(&why));
                let unreached = unreached(&[(introducer.clone(), Unfound::Unasked(why))]);
                return self.waits(nowhere, &unreached, known).await;
            }
            self.report.send_replace(Reaching::Carried);
            tokio::select! {
                () = self.halo.unlinked(computer) => {}
                () = self.leads_otherwise(known) => return self.lets_itself_in(),
            }
        }
    }

    /// Returns once what is known of the network leads another way than this one: a card noted is no reason to look it
    /// up again.
    async fn leads_otherwise(&self, known: &mut watch::Receiver<Network>) {
        let otherwise = known.wait_for(|now| !now.leads_as(self.network));
        if otherwise.await.is_err() {
            pending().await
        }
    }

    /// What this device links with has it asked again whose key this is.
    fn lets_itself_in(&self) {
        self.halo.names_itself();
        self.report.send_replace(Reaching::Seeking);
    }

    /// Tells where the way stands, until something it hangs on has changed. An introducer of the `unreached` is asked
    /// once this device links with it, and one that had its say once that link ended: over the same one it says the same.
    async fn waits(
        &self,
        now: Reaching,
        unreached: &[PublicKey],
        known: &mut watch::Receiver<Network>,
    ) {
        self.report.send_replace(now);
        let moves = self.introducers.iter().map(|seat| {
            let (halo, key) = (self.halo, &seat.key);
            let had_its_say = halo.path(key).is_some() && !unreached.contains(key);
            async move {
                match had_its_say {
                    true => halo.unlinked(key).await,
                    false => halo.linked(key).await,
                }
            }
        });
        let mut moves: FuturesUnordered<_> = moves.collect();
        let node = self.to.node();
        let linked = async {
            match &node {
                Some(node) => self.halo.linked(node).await,
                None => pending().await,
            }
        };
        tokio::select! {
            Some(()) = moves.next() => {}
            () = linked => {}
            () = self.leads_otherwise(known) => {}
        }
        self.report.send_replace(Reaching::Seeking);
    }
}

#[cfg(test)]
mod tests;
