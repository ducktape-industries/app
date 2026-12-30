//! A network reached by its link. This device goes straight to the computer it last knew there, where an account of the
//! network holds the key it links by, and to each it knows an address of (`beside`), which shows first that it runs the
//! network. Else, or where none of them opens it, it asks the network's introducers which computer runs it now, and one of
//! them carries a first link there once something is asked of the network. The network is one, however many bases this
//! device asks it at (`Leading`).

mod beside;

use std::future::pending;

use abi::role::halo::Coordinator;
use ducklink::Computer;
use finding::{Known, Sought, Turned};
use futures::StreamExt as _;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use halo::{Located, Path, Unasked, Unfound};
use noded_client::is_offline;
use noded_client::ways::At;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub sought: Sought,
    pub introducers: Vec<Coordinator>,
    /// The computers this device knows an address of, and those: an invitation named them, or they said so themselves.
    pub computers: Vec<Computer>,
    /// The computer that ran it last, as its newest card says.
    pub computer: Option<[u8; 32]>,
    /// An account there holds the key this device links by, so the network's computers link with it directly.
    pub let_in: bool,
}

impl Network {
    fn leads_as(&self, other: &Network) -> bool {
        self.let_in == other.let_in
            && self.introducers == other.introducers
            && self.computers == other.computers
    }
}

/// The card that opened a network, and whether an introducer gave it, as one does that finds the network by its link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItsCard {
    pub known: Known,
    pub is_introduced: bool,
}

/// How far a network reached by its link has come, the newest card that opened it, and the bases it is asked at.
pub struct Finding {
    pub reaching: watch::Receiver<Reaching>,
    pub card: watch::Receiver<Option<ItsCard>>,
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
    /// Nobody introduces this device to the network, and no computer of it answers where this device knows one.
    NotThere,
    /// No introducer answered.
    Unasked,
    /// The introducer leads nobody there: its operator lets it carry no links.
    Uncarried,
    /// No network is registered by this link.
    Unknown,
    /// None of the network's computers answers the introducer, or the one this device went to itself gave no card.
    Away,
    /// What the introducer named, or the computer this device went to itself, is not the network this device goes by.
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

/// Why a computer this device went to itself did not open the network.
enum Astray {
    /// This device did not link with it, and what kept it from that.
    Unlinked(Vec<(PublicKey, Unmet)>),
    /// It answered, and did not show that it runs the network.
    PassedOver(Nowhere),
}

type Strays = Vec<(PublicKey, Astray)>;

pub(crate) struct Bound {
    pub(crate) known: watch::Receiver<Network>,
    pub(crate) opened: mpsc::UnboundedReceiver<Opening>,
    pub(crate) again: Arc<Notify>,
    pub(crate) card: watch::Sender<Option<ItsCard>>,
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
        card,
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
            () = led(&halo, &mut known, &to, &report, &card) => None,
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
        {
            let known = known.borrow();
            next.coordinate(seats(&known.introducers));
            next.peer([reached_where_coordinators_say(node.clone())]);
            beside::tells_where(&next, &known.computers);
        }
        if !carries_before(halo, &next, &node).await {
            return Ok(next);
        }
    }
}

struct Way<'a> {
    halo: &'a Arc<Halo>,
    network: &'a Network,
    introducers: Vec<Seat>,
    to: &'a To,
    report: &'a watch::Sender<Reaching>,
}

/// Leads to the network by `halo` until other computers are known, or other addresses of them, than as it set out: a
/// halo of its own dials those first, before the computers hear of this device ([`Node::at`]).
async fn led(
    halo: &Arc<Halo>,
    known: &mut watch::Receiver<Network>,
    to: &To,
    report: &watch::Sender<Reaching>,
    card: &watch::Sender<Option<ItsCard>>,
) {
    let set_out_to = known.borrow().computers.clone();
    loop {
        let network = known.borrow_and_update().clone();
        if network.computers != set_out_to {
            return;
        }
        let way = Way {
            halo,
            network: &network,
            introducers: seats(&network.introducers),
            to,
            report,
        };
        halo.coordinate(way.introducers.iter().cloned());
        let went = tokio::select! {
            went = way.goes_itself() => went,
            () = way.leads_otherwise(known) => {
                way.lets_itself_in();
                continue;
            }
        };
        let astray = match went {
            Ok((computer, shown)) => {
                if let Some(known) = shown {
                    card.send_replace(Some(ItsCard {
                        known,
                        is_introduced: false,
                    }));
                }
                to.leads(&computer);
                match network.let_in {
                    true => way.stays(&computer, known).await,
                    false => way.stays_as_a_stranger(&computer, known).await,
                }
                continue;
            }
            Err(astray) => astray,
        };
        if way.introducers.is_empty() {
            let now = way.went_itself(&astray);
            way.waits(now, &[], &astray, known).await;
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
                way.waits(now, &unreached(&unfound), &astray, known).await;
                continue;
            }
        };
        card.send_replace(Some(ItsCard {
            known: located.known.clone(),
            is_introduced: true,
        }));
        if !network.let_in {
            way.named(&located, known).await;
            continue;
        }
        let computer = &located.computer;
        halo.peer([reached_where_coordinators_say(computer.clone())]);
        match halo.sought_directly(computer).await {
            Ok(()) => {
                to.leads(computer);
                way.stays(computer, known).await;
            }
            Err(unmet) if turned_down(&unmet) => way.named(&located, known).await,
            Err(mut unmet) => {
                unmet.retain(|(key, _)| key != computer);
                let unreached = unmet.iter().filter(|(_, step)| *step == Unmet::Unreached);
                let unreached: Vec<_> = unreached.map(|(key, _)| key.clone()).collect();
                let now = way.came_to(&unmet);
                let astray = [(computer.clone(), Astray::Unlinked(unmet))];
                way.waits(now, &unreached, &astray, known).await;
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
    /// The computer an account there let this device in on last.
    fn last(&self) -> Option<&[u8]> {
        let last = self.network.computer.as_ref().map(<[u8; 32]>::as_slice);
        last.filter(|_| self.network.let_in)
    }

    /// The computers this device seeks before it asks an introducer: the last one it was let in on, and each it knows an
    /// address of.
    fn goes_itself_to(&self) -> Vec<PublicKey> {
        let beside = self.network.computers.iter();
        let keys = self
            .last()
            .into_iter()
            .chain(beside.map(|it| it.key.as_slice()));
        let mut computers: Vec<PublicKey> = Vec::new();
        for computer in keys.filter_map(|key| PublicKey::decode(Copying(key)).ok()) {
            if !computers.contains(&computer) {
                computers.push(computer);
            }
        }
        computers
    }

    /// Goes to each computer it knows itself, all at once, and to the first that opens the network ([`Way::opens`]). One
    /// that links and says nothing keeps this device from no other: until it says something, each this device did not link
    /// with is asked as well once a link to it stands.
    async fn goes_itself(&self) -> Result<(PublicKey, Option<Known>), Strays> {
        let computers = self.goes_itself_to();
        let seats = computers.iter().cloned();
        self.halo.peer(seats.map(reached_where_coordinators_say));
        beside::tells_where(self.halo, &self.network.computers);
        let asked = computers.iter().map(|computer| self.opens(computer));
        let mut asked: FuturesUnordered<_> = asked.collect();
        let mut linked: FuturesUnordered<BoxFuture<'_, &PublicKey>> = FuturesUnordered::new();
        let mut astray = Vec::new();
        loop {
            let (computer, why) = tokio::select! {
                opened = asked.next() => match opened {
                    Some(Ok(opened)) => return Ok(opened),
                    Some(Err(strayed)) => strayed,
                    None => return Err(astray),
                },
                Some(computer) = linked.next() => {
                    astray.retain(|(unlinked, _)| unlinked != computer);
                    asked.push(self.opens(computer));
                    continue;
                }
            };
            if matches!(why, Astray::Unlinked(_)) {
                linked.push(Box::pin(async move {
                    self.halo.direct(computer).await;
                    computer
                }));
            }
            astray.push((computer.clone(), why));
        }
    }

    /// The network opened at `computer`, with nobody between the two. An account there let this device in on the last one
    /// it was on; every other shows by a card of its own that it runs the network, since anybody writes a link and names
    /// a computer in it.
    async fn opens<'c>(
        &self,
        computer: &'c PublicKey,
    ) -> Result<(PublicKey, Option<Known>), (&'c PublicKey, Astray)> {
        let linked = self.halo.sought_directly(computer).await;
        linked.map_err(|unmet| (computer, Astray::Unlinked(unmet)))?;
        if self.last() == Some(&computer[..]) {
            return Ok((computer.clone(), None));
        }
        let card = beside::card_of(self.halo, computer, &self.network.sought).await;
        let card = card.map_err(|why| (computer, Astray::PassedOver(why)))?;
        Ok((computer.clone(), Some(card)))
    }

    fn came_to(&self, unmet: &[(PublicKey, Unmet)]) -> Reaching {
        let at = |key: &PublicKey| named_at(&self.introducers, key);
        let steps = unmet.iter().map(|(key, step)| (at(key), *step));
        came_to(steps.collect(), is_offline())
    }

    /// What a person is told where nobody introduces this device and the computers it went to did not open the network.
    /// At which addresses it knew them says nothing to anybody, and one that is not of the network matters only where
    /// every other had its say too.
    fn went_itself(&self, astray: &[(PublicKey, Astray)]) -> Reaching {
        let mut unmet = Vec::new();
        let mut passed_over = None;
        for (_, why) in astray {
            match why {
                Astray::Unlinked(steps) => unmet.extend_from_slice(steps),
                Astray::PassedOver(why) => passed_over = passed_over.max(Some(*why)),
            }
        }
        let knows_none = unmet.is_empty();
        if let Some(why) = passed_over.filter(|_| knows_none) {
            return Reaching::Nowhere(why);
        }
        match self.came_to(&unmet) {
            Reaching::Unmet(steps) if knows_none || turned_down(&unmet) => Reaching::Unmet(steps),
            Reaching::Unmet(_) => Reaching::Nowhere(Nowhere::NotThere),
            now => now,
        }
    }

    /// Stays with `computer`, which knows no key of this device, as on a link an introducer carries.
    async fn stays_as_a_stranger(
        &self,
        computer: &PublicKey,
        known: &mut watch::Receiver<Network>,
    ) {
        self.report.send_replace(Reaching::Carried);
        tokio::select! {
            () = self.halo.unlinked(computer) => {
                self.report.send_replace(Reaching::Seeking);
            }
            () = self.leads_otherwise(known) => self.lets_itself_in(),
        }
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
                    let now = known.borrow_and_update();
                    introducers = seats(&now.introducers);
                    beside::tells_where(self.halo, &now.computers);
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
                return self.waits(nowhere, &unreached, &[], known).await;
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

    /// Tells where the way stands, until something it hangs on has changed, as one of the computers that led `astray`
    /// links with this device after all, with nobody between the two: a link an introducer still carries to one is let go
    /// first, for it is no way to a network this device is let in on. An introducer of the `unreached` is asked once this
    /// device links with it, and one that had its say once that link ended, as is a computer: over the same one it says
    /// the same.
    async fn waits(
        &self,
        now: Reaching,
        unreached: &[PublicKey],
        astray: &[(PublicKey, Astray)],
        known: &mut watch::Receiver<Network>,
    ) {
        self.report.send_replace(now);
        let carried = astray
            .iter()
            .filter(|(computer, _)| self.halo.path(computer) == Some(Path::Introduced));
        for (computer, _) in carried {
            self.halo.unlink(computer);
        }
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
        let computers = astray.iter().map(|(computer, why)| async move {
            match why {
                Astray::Unlinked(_) => self.halo.direct(computer).await,
                Astray::PassedOver(_) => self.halo.unlinked(computer).await,
            }
        });
        let mut computers: FuturesUnordered<_> = computers.collect();
        tokio::select! {
            Some(()) = moves.next() => {}
            Some(()) = computers.next() => {}
            () = self.leads_otherwise(known) => {}
        }
        self.report.send_replace(Reaching::Seeking);
    }
}

#[cfg(test)]
mod tests;
